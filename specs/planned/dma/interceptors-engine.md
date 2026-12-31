# Feature 10: interceptors in the engine

Status: built; the [questions](#questions-for-the-human) decided by the human (2026-12-31), the design read's findings in [The design read](#the-design-read). Milestone: [dma](README.md). Concept,
scope, and decisions: [interceptors.md](interceptors.md), "The fast path". Builds on [feature 9](interceptors-bus.md) and
replaces [feature 6b](watches-engine.md), whose parts it takes over where [the table](#what-carries-over-from-6b) says so.
Every `file:line` is at 024eb720b; `lib.rs`, `native.rs`, `map.rs`, and `routine.rs` are `crates/sim-engine/src/`'s,
`site.rs` stands for `crates/sim-arch-armv8m/src/translate/memory.rs`, `block.rs` is `crates/sim/src/exec/block.rs`.
**[M]** marks what the prototype measured or ran ([its results](spikes/interceptors/engine-results.txt)), **[E]** an
estimate, **[U]** what nobody verified. Costs are host instructions under callgrind, but where they are cycles.

## Goal
On a chip that lists an interceptor, the generated code serves an access inline while no range lies at or below it in its
memory, and every other access takes the helper, whose walk feature 9 built. Done when:
- a core beside the test DMA makes the same observations with the transfers lazy and eager, whole and at every slicing,
  but for the two [limits](#risks-and-limits) that a test pins; no transfer writes code (feature 11);
- the translator of a chip that lists an interceptor has its map: feature 9's condition is gone;
- on a chip that lists none the generated code of every benchmark is the same, and no window of `./x bench` rises by more
  than 0.25 %;
- [the targets](#the-spike) hold on the bench machine with an interceptor listed, by a patch that isn't committed;
- an interceptor listed on the bench machine costs each eager kernel of `dmabench` at most the
  [listing's target](#the-listings-cost);
- `./x gate` passes, and `./x memcheck -p sim-engine -p sim-model-cortex-m`, since a word of the context now bounds a
  host access and the one core beside an interceptor is `sim-model-cortex-m`'s.

**The user** is the test DMA beside a core (`lazy_master.rs` of `sim-model-cortex-m`'s tests). Out: the transfer's
description, translated code in a range, `BenchDma`'s lazy form, and the bench machine's list (11).

## The interface
**None for a peripheral's author.** `View::intercept` keeps its text; [a set ends the run](#when-the-limits-are-written)
to make that text true. For an architecture's author, in `sim`, two items as approved for 6b, with the new names, and two
for an exception's frame:

```rust
pub struct Layout {
    // ... as today, and:
    /// The offset from the context's base of the limits that the code compares with, on a chip that lists an interceptor
    /// ([`Chip::INTERCEPTORS`](crate::memory::Chip::INTERCEPTORS)): for each memory of [`Layout::map`], for reads and
    /// then for writes, a `u32` for each width and one for a frame ([`BlockOut::FRAME`]). `None` on every other chip,
    /// whose limits are immediates of the code.
    pub limits: Option<i32>,
}

impl BlockOut {
    /// The bytes of the eight words that an exception's entry stores and its return loads by one test.
    pub const FRAME: u32 = 32;

    /// The displacement from the stack pointer of the limit of memory `k` of the map for an access of `width` in
    /// `direction`: the `u32` that its offset into the memory must lie below to be taken inline. It keeps the access
    /// below the lowest range that an interceptor configured in the memory for the direction, and a write below the
    /// translated code. `None` on a chip whose limits are immediates: a read's is the memory's end, a write's
    /// [`BlockOut::write_limit`].
    pub fn limit_at(&self, k: usize, direction: Direction, width: Width) -> Option<i32>;

    /// [`BlockOut::limit_at`] for [`BlockOut::FRAME`] bytes, the offset their first byte's.
    pub fn frame_limit_at(&self, k: usize, direction: Direction) -> Option<i32>;
}
```

| Choice | Rejected | Why |
|---|---|---|
| `Layout::limits`, one offset | an offset in each `MapRange` | the engine alone knows the order of the words; `MapRange` stays as it is |
| `limit_at` answers `None` for immediates | a flag and two functions | the emitter can't read a word that isn't there |
| the frame's own limit | the last word's limit compared too, no new item | 0 instructions more in `irqbench`; the other form 1.1 to 1.7 % **[M]** ([question 2](#questions-for-the-human)) |
| `FRAME`, a constant of `sim` | a constant of `Translate` | one architecture has frames; `BlockOut::STAGE` is there likewise |

The prototype has one function for both limits, by the access's bytes; these two names aren't built.

Crate interfaces, `#[doc(hidden)]`, of `Bus`: `INTERCEPTS`, whether the chip lists one; `range_changes(&self) -> u64`, the
number of sets and releases so far; `free(&self, (base, len): (u32, u32), write: bool) -> u32`, the bytes from `base` on
below the lowest range of the direction. The number isn't part of a bus's `==`.

## How it works
```text
 a set or a release of a range (View::intercept, release)
        │ the bus counts it; a set ends the core's run after its instruction
        ▼
 the next run starts: Translator::run finds another count, or another bus ──► writes the context's words
        ▼
 site:  lea ecx, [rax - base] ; cmp ecx, [context limit] ; jae cold       one compare, as today
        │ below: inline            │ at or above it
        ▼                          ▼
      done             memories 1 to 7, the routines ──► the helper ──► the page marked? ──► the walk (feature 9)
```

### The words
- **Per memory, direction, and size:** 8 memories, reads and writes, the three widths and the frame: 64 words of 4 bytes.
  They go behind the indirect table, so the table's offset stays 208 (`native.rs:1902`), and with it the code of every
  chip that lists none.
- **A limit** is `map::limits` (`map.rs:102`) of the bytes that are free: for a read the memory's bytes below the lowest
  range of reads that touches it; for a write the lower of that for writes and of the code's (`Map::write_limits`, `:208`).
  A frame's is the free bytes less 31, none below 0.
- **A range in the middle** lowers the limit to its start. What lies below stays inline; what lies above, on whatever
  page, takes the helper: 55 instructions more a read and 58 a write **[M]**. The value 0, as in 6b, costs the same above
  and that much below, too, and saves nothing: the kernels don't differ but `copy`, +0.5 % **[M]**.
- **Reads and writes apart:** a DMA's input is a range of writes, so the core's loads beside it stay inline. And each
  memory apart: a range in a RAM leaves the flash's constants inline.
- **The encoding** is 6b's, `cmp ecx, dword [rsp + at] ; jae cold`, in the one function that writes a memory's test
  (`site.rs:208`); [its alternatives](spikes/watches/forms.md) were measured there.

### When the limits are written
**Where a run starts,** in `Translator::run` (`lib.rs:543`): where the key of the bus's code or the count of changes is
another than the context's words are of. A constant of the chip leaves the test out elsewhere.
- **A set ends the run.** Feature 9 says that a range holds from the core's next instruction. Today only a slot moved
  before the run's end, or an input of the core, ends a run (`agenda.rs:77`). A register's callback that sets the ranges
  itself, with its next wake-up past the run's end, ends nothing: the core then loads stale bytes inline until the run is
  over. **[M]**: 4 acts of the enumeration differ. So `View::intercept` (`view.rs:331`) sets the agenda's `moved`, which
  every path out of a callback reads already (`memory.rs:3000`, `:3160`). A DMA that starts by a wake-up at its own instant,
  as the test DMA, pays nothing: its run ends anyway.
- **A release ends nothing:** the limits stay low until the next run, slower and never wrong.
- **Two translators of one bus** each compare the count with their own. **Another bus** and a clone have another key.
- **Not inside the helper:** 6b tried it and no act changed. It would lift [the frame's limit](#risks-and-limits) alone.

### Each way of the core to memory
| Way | What happens |
|---|---|
| a block's accesses, `LDM` and `STM`, the cold path's memories 1 to 7 | one function, `access_memory` (`site.rs:208`) |
| the stepping version, the cold copies | the same emitter; nothing of their own |
| an exception's frame, entry and return (`exception.rs:276`, `:546`) | its one compare reads the frame's word; the immediate bound stays on a chip that lists none |
| a small range | the routines keep their immediates (`routine.rs:210`). While a range touches a small range, the three context words of the direction name a routine that serves nothing, `clc ; ret`, and the access goes on to the helper |
| a fetch | as it is: the translator reads the bytes of its instant (feature 9, question 6; feature 11) |
| the helper, `Bus::read` and `write` | unchanged: the mark decides (`native.rs:744`, `:1236`), so an access above a limit on a page with no range costs no walk |

### The write limit of the code tracking
**The lowering stays, its flush too.** `Engine::translate` (`lib.rs:738`) finds a limit that falls, takes a fresh key, and
`check` flushes and calls `Engine::relimit` (`:714`). There the engine writes the context's words as well, and it must
keep the ranges' bound: a block first translated while a range stands would raise it **[M]**. A release raises a write's
limit to the code's, never past it **[M]**. `Limits::held` stays the code's alone, so `falls` and the routines' immediates
don't move with a range.

With the frame's word no block of such a chip holds a write limit, so the flush could go there. It stays, since another
translator of the bus learns of a lowering by the key alone, a chip that lists none needs it, and it happens a few times in
a program ([question 4](#questions-for-the-human)).

## The listing's cost
Feature 9's code costs the eager transfers on a chip that lists an interceptor: `dmabench`'s kernels 1.66 to 8.22 %, its
mix 3.9 % **[M]**. `made` (`master.rs:302`) is no longer inlined into `wake_master`, and it reads the bus's own table:
51 instructions a transfer in `copy` **[M]**. This feature fixes it (the human, question 1):
- **The shape:** `made` goes back into `wake_master`, and only the walk stays out of line. The route is still read at
  each transfer, so feature 9's test of a range set by a master's `wake` that its next transfer meets keeps passing.
- **Measured** with `made` forced inline: +0.37 to +1.67 % for the kernels, `copy` +0.72 %, `head` the worst
  ([the lazy spike's results](spikes/lazy/results.txt), "inlined") **[M]**.
- **The target:** at most 2 % for each eager kernel over its window with none listed, for the listing alone; built at
  -0.07 to +1.54 %, the mix +0.92 % **[M]**.
- **Not moved by it:** `membench-code` +2.90 %, `membench-registers` +2.97 %, `sigbench-sampling` +2.71 %, which are the
  helper's three instructions an access **[M]**.
- **Measured by** the patch that lists `BenchDma` on the bench machine, not committed.

## What carries over from 6b
| Part of [watches-engine.md](watches-engine.md) | Here |
|---|---|
| the limits in the context, the encoding, one emitter, written where a run starts, two literals and the size in others' tests | holds, with the new names |
| the value 0 for every memory while a watch stands | changes: the range's start, per memory and direction |
| the frame: `cmp dword [limit], 0` before an immediate | goes: a limit in the middle isn't 0, and the frame may lie above it |
| the routine that serves nothing | changes: per direction, and only while a range touches a small range |
| a flag in the context, `Bus::is_watched` | goes: the count of changes, since a second set must be seen, too |
| the write limit's two carriers | goes: the frame has a word |
| `may_meet`, the hull, `Bus::meet`, the catch-ups after a run | goes: feature 9's mark, walk, and `settle` |
| fetches from an output, a transfer turned eager, `eager`, the fault of a fetch | to feature 11, with its tests |
| its bounds against the tree without 6a and 6b | go: the measure is the gate's, against `main` |

**Its design read's findings and reproducers:**

| Finding | Applies? | The answer |
|---|---|---|
| a fetch past a stale halfword raises a fault that no eager run has ([fetchend.rs](spikes/watches/fetchend.rs)) | not here: no range holds code | feature 11 takes the reproducer |
| a frame in a target's window starts the transfer inside a run ([framerun.rs](spikes/watches/framerun.rs)) | yes, the same three outcomes **[M]** | a limit, pinned by the test |
| two cores in turns of several cycles | yes, the same 8 of 160 runs **[M]** | a limit, pinned by the test |
| the cost of a unit hangs on the shape of `made` | yes, and it's in feature 9's code now | [question 1](#questions-for-the-human) |
| `limit_at` takes `sim`'s `Direction` | yes | taken |
| with a watch, reads stayed inline where only the host address changed (round 2) | no | no host address is touched |
| the enumeration's acts of the core ([core.rs](spikes/watches/core.rs)), a small RAM ([small.rs](spikes/watches/small.rs)) | yes | ported and widened: [engine-core.rs](spikes/interceptors/engine-core.rs) |
| random programs and halts ([rndwatch.rs](spikes/watches/rndwatch.rs), [rd.rs](spikes/watches/rd.rs)) | yes, not ported **[U]** | the seeds of `lazy_master.rs`, which gain a `BKPT` in the middle |

## The spike
[engine-limits.patch](spikes/interceptors/engine-limits.patch) is this design on feature 9's code, about 200 lines.
`BenchDma`'s lazy stand-in, [engine-lazy-dma.patch](spikes/interceptors/engine-lazy-dma.patch), goes on it and moves its
units by feature 9's `Bytes`. With none listed, the generated code of 80 of 80 benchmarks is the same; no form changes a
guest cycle **[M]**.

**One access of the core,** the loop's share included **[M]**:

| | Read | Write | Target |
|---|---:|---:|---:|
| SRAM, a chip that lists none; one listed, no range; below a range | 11 | 11 | the same |
| above a range, on another page | 66 | 69 | 75 |
| on a range's page, beside it | 201 | 231 | feature 9's targets and 15 |
| in the range, the catch-up empty | 208 | 239 | the same |
| the limits written anew after a change: two memories, no small range | 325 | | 400 |

**Listed, no range set,** percent of the window. "The limits" compares with the same tree listed with its immediates kept,
"listing" that one with none listed: feature 9's helper, walk, and wake-ups **[M]**.

| | The limits | Listing | Target, the limits alone |
|---|---:|---:|---:|
| CoreMark; Embench's 19 | +0.05 %; 0.0 % | +0.05 %; 0.0 % | 0.25 % |
| `membench-system`, `-arrays`, 18 | up to +0.05 % | up to +0.05 % | 0.25 % |
| `membench-code`, 9 | up to +0.03 % | +1.6 to +3.5 % | 0.25 % |
| `membench-registers`, its mix | 0.0 % | +2.97 % | 0.25 % |
| `irqbench`, 8 | up to +0.61 %, `systick-wfi` | up to +0.2 % | 1 % |
| `sigbench`, 6 | up to +0.02 % | +1.3 to +2.7 % | 0.25 % |
| `dmabench`, eager, 11 | up to +0.46 %, `2d-irq` | +1.7 to +8.2 % | 1 % |

**Host cycles,** feature 9's tree with none listed against this one with one listed and no range, so the limits and the
listing together **[M]**. Whole runs, one at a time, each round begun with at most a fifth of the machine busy, interleaved; each side linked in 5 random orders of
its functions, 5 rounds each. The median of the orders, [their range], and the base's own range over its orders:

| | Change | Base's range | Target |
|---|---:|---:|---:|
| CoreMark | +3.8 % [+3.7, +4.4] | -0.1 to +0.2 | 5 % |
| Embench's 19, the median | +2.6 % | | 4 % |
| its worst: `edn`, `matmult-int`, `statemate`, `crc32` | +9.8, +8.9, +8.2, +5.0 % | -0.6 to +0.9 | named, no target |
| `membench-system`; `-arrays` | +3.1 % [+1.7, +4.1]; +0.9 % [0.0, +1.7] | -0.8 to +1.2 | 5 % |
| `membench-code` | +1.7 % [+1.3, +2.5] | -1.2 to +0.4 | 5 % |
| `membench-registers`; `sigbench` | +2.0 % [+0.6, +5.6]; +0.4 % [+0.1, +0.6] | -0.9 to +6.9 | none: the placement moves them more |
| `irqbench`, its mix and 5 kernels | -0.2 to +2.8 % | -3.9 to +6.9 | none, as above |

So the cost that the human accepted, 3 to 4 % of compute code, holds. `embench-nsichneu` takes 16.8 % fewer cycles, as it
did for 6b; why is **[U]**. `dmabench` wasn't measured in cycles.

**While ranges stand,** the lazy stand-in's windows against the same transfers with the core's limits left open **[M]**:
`2d-irq` +7.0 %, `copy` +0.2 %, `2d-poll` and the seven others 0.0 %. `2d-irq` stores 319 000 words above the ranges. The
3.1 % that [feature 9](interceptors-bus.md#the-spike-a-configured-page) proposed as this feature's cost counted Rust's
instructions alone, not the site's cold path. Against eager transfers on the same chip `copy` falls by 91 %, `2d-irq` by
79 %, `2d-poll` by 65 %; the others rise by up to 8.4 %, the stand-in's search for conflicts, which is feature 11's.
**Target:** `2d-irq` at most 8 % over open limits.

**Each rule left out** makes acts of the core differ, whole or cut at every cycle or every seventh. None left out, 0 of 562
differ in 134 880 runs; the first four rows are of 559 **[M]**:

| Left out | Acts that differ |
|---|---:|
| the limits | 172 |
| the routines' words | 66 |
| the frame's word | 36 |
| a set ends the run | 4 |
| the ranges' bound at a lowering | 1 |
| the code's bound at a release | 1 |

## Tests that decide "done"
- **`lazy_master.rs` with the map on,** unchanged: its 51 tests pass on the prototype, and 22 fail with the limits left
  out **[M]**. Its seeds gain a small RAM, an output above and below the stack, a start in the register's callback, and a
  `BKPT` in the middle.
- **The enumeration of the core's acts** in translated code, from `engine-core.rs`: the output at a memory's start, in its
  middle, in a small RAM, and the input in the flash; each width at the first and last bytes and just beside, unaligned,
  `LDM`, `STM`, `LDRD`, `STRD`, frames in, across, and above the ranges; a start in a callback; code first translated and
  rewritten beside a range. Each row of the table above is a rule with an act that fails without it.
- **The pinned limits:** `engine-frame.rs`'s three handlers, and two cores in turns of 1, 3, 8, and 50 cycles.
- **Unit tests:** `free` at a range's edges, across a memory's start and end, for each direction, and with two ranges; the
  words after a set, a release, and a lowering; a run on another bus and back; a clone; a range in one small range while
  the other direction's routines serve.
- **The emitter:** the encoding of each form and of both frames, with and without `Layout::limits`.
- **No allocation, no flush, and no block compiled** by a set or a release once warm.
- **A chip that lists none:** the generated code compared with feature 9's on every benchmark, and `./x bench`.

**Tests of others that change:** two literals of `Layout` gain `limits: None` (`block.rs:1715`,
`sim-arch-armv8m`'s `translate/tests.rs:242`), and the pinned size of the context goes from 65 840 to 66 096
(`native.rs:1903`). With the literals changed, that size is the one failure of the four crates' unit and doc tests on the
prototype **[M]**.

## Questions for the human
1. **What listing costs eager transfers.** On feature 9's code the bench machine with an interceptor listed and its map
   back takes 3.9 % more instructions in `dmabench`'s mix, 1.7 to 8.2 % in its kernels, 2.9 % in `membench-code`, and
   1.4 % in `sigbench` **[M]**; the prototype's -1.2 to +0.8 % for `dmabench` came from another shape of the code **[E]**. It isn't
   the limits. In `copy` it's 51 instructions a transfer of the master, whose `made` the compiler no longer inlines and which reads
   the marked table **[M]**. It shows at feature 11's merge, when the bench machine lists one.
   (a) Feature 11 starts with it and measures the shapes. (b) This feature does. (c) It's accepted and named at the merge.
   **Recommended: (a),** since feature 11 changes the same code.
2. **An exception's frame.** (a) A limit of its own: `BlockOut::FRAME` and `frame_limit_at`, no instruction more. (b) The
   immediate as today, and the frame's last word compared with `limit_at`'s word: no new item, three instructions a frame,
   `irqbench` +1.3 %, `svc-number` +1.7 % **[M]**, and the code keeps a second carrier of the write limit.
   **Recommended: (a).**
3. **A set of a range ends the core's run.** (a) `View::intercept` does it, so feature 9's text holds for every author.
   (b) A master sets a range only in a wake-up or with a slot at the instant, a rule in the text that a debug build can't
   check. (c) The limits are written inside the helper, too: a test after each callback. **Recommended: (a).**
4. **The lowering's flush on a chip that lists an interceptor.** (a) It stays: one mechanism for both kinds of chip.
   (b) It goes there, and the count of changes tells the other translators: no flush, and a second way.
   **Recommended: (a).**
5. **The targets** of [the spike](#the-spike), measures of this feature's own code beside the gate's comparison with
   `main`. **Recommended:** as listed.
6. **The two limits,** a frame that starts a transfer and two cores in turns, stay as decided for 6b, and the three changes
   in others' tests are approved. **Recommended:** yes.

## Against the decisions
- **"Each inline access compares with a limit in the context":** the routines of the small ranges don't. Their words in the
  context say whether they serve at all, so while a range touches one small range the others of its direction take the
  helper, too.
- **"A change writes the limits of the memories it touches":** the next run's start writes all of them, once for any number
  of changes, in about 325 instructions **[M]**.

## Invariants
- **`limits-below-the-ranges`**, new: a run that starts finds each limit of its context at or below the lowest range of its
  memory and direction, and the routines' words of a direction with a touched small range the one that serves nothing. No
  type carries it: words that machine code reads. Exit: stale bytes. Tests: the enumeration, the seeds.
- **`limits-inside-the-memory`**, new: each limit is at most the memory's bytes less the access's plus 1, since
  `map::limits` of at most its length writes it. Exit: a host access outside the region. Tests: the words' unit tests,
  memcheck.
- **`write-below-code`** ([the site](../../architecture/access-site.md#invariants-not-enforced-by-types)) widens to the
  context's words.

## Risks and limits
- **The stack above a DMA's buffers.** A limit is an upper bound, so with buffers low in a RAM and the stack at its top each
  push and each local takes the helper while a transfer stands: six times an inline access **[M]**. How long that is in
  firmware is [the forms'](spikes/watches/forms.md#weighed-by-firmwares-counts) estimate, not measured.
- **An exception's frame that starts a transfer** doesn't end its run
  ([agenda](../../architecture/agenda.md#limits)); an unaligned store after it, in the same run, may differ from the eager
  run's. Only a stack pointer in a peripheral's window gets there.
- **Two cores in turns** of several cycles: [6b's limit](watches-engine.md#limits).
- **The translator's own code moves.** With none listed the prototype's windows rise by up to 0.44 % (`sigbench-periodic`;
  CoreMark 0.29 %), over the 0.25 % of "done when": link-time optimization no longer inlines dynasmrt's `write_value`, a
  trap that `FAILED_APPROACHES.md` names with the way to find its cause. Which line does it is **[U]**; three weren't it.
- **Not verified [U]:** memcheck on the prototype, host cycles while a range stands and of `dmabench`, a chip with two interceptors beside a
  core.

## The design read
No large finding: the mechanism can be built on the code as it is, and the limits are exact for each width, for
unaligned and signed loads, and for frames. What the author does beyond the text above:
- **The docs' texts** are written anew from this design, not taken from
  [6b's table](watches-engine.md#texts-that-become-false), which is wrong here: a limit isn't 0 while a range stands,
  not all words change, a frame has a word of its own, and the flush isn't for a frame's immediate. Also:
  `exceptions.md`'s "their stores carry the write limits, which a flush renews"; the rustdoc of `Agenda::moved` and
  `Slots::set`, since `moved` also means that a range was set; `agenda.md`'s limit on a frame; and the hot-path list of
  `coding-guidelines.md` with the write at a run's start and its allocation test.
- **Two interceptors beside a core:** a chip with two lazy masters, ranges of both in one memory and in two, the lower
  released while the higher stands, both met by one access in the chip's order, lazy against eager.
- **`write-below-code` on a chip that lists an interceptor and has no range:** 6b's `lowered.rs` and `patched.rs` there,
  a frame that reaches code translated after its block, and the leave-out's row that `relimit` writes the context at a
  lowering inside a run.
- **The 0.25 % with none listed,** which the prototype misses by up to 0.44 %: `nm` for dynasmrt's `write_value` after
  each step, and LLVM's inline remarks at the link's optimization at the first miss, as `FAILED_APPROACHES.md` has it;
  a miss that stays goes to the human.
- **The seeds** of `lazy_master.rs` draw no `LDRD` or `STRD`, use three slices, and stop at their one `BKPT`: random
  slices and both instructions are added, or the enumeration is named as the cover of what `rndwatch.rs` and `rd.rs`
  held.
- **A change's 325 instructions** hold for two memories and no small range; a chip with many small ranges is **[U]**.
- **`fetchend.rs`,** 6b's reproducer of a fetch, is feature 11's test.

## Mechanisms, and what goes
**Added:** the limits in the context, in place of the site's and the frame's immediates on a chip that lists an
interceptor; the routine that serves nothing; the count of changes. **Deleted:** the condition of `native::chipset`
(`native.rs:1692`). About 200 lines of code **[E]**, by one author: the words and the emitter, then the run's start and
the set, then the tests.

**Docs that change:** `access-site.md` (the site, the write limit, the routines, and "both immediates" in Decisions, by
[6b's table](watches-engine.md#texts-that-become-false) with "a chip that lists an interceptor" and without its sentence on
a frame's immediate); `memory.md` ("The translator gets no map" goes); `agenda.md` (a set of a range ends the run);
`exceptions.md` ("below its write limit" is a word there); the rustdoc of `MapRange`, `BlockOut::write_limit`, and
`Bus::end_run_at`.

## Decisions
The human's are in [interceptors.md](interceptors.md#decisions): the limit in the context and its cost, no entry check and
no second version of a block; in [interceptors-bus.md](interceptors-bus.md#decisions): a range holds from the next
instruction. This note's proposals become decisions once agreed.
- The six [questions](#questions-for-the-human) (the human, 2026-12-31): this feature fixes what listing an interceptor
  costs the eager transfers, measured with a patch that lists one on the bench machine, so that feature 11 measures
  its own cost alone, (b) of question 1 and not the recommended (a); an exception's frame has a limit word of its own,
  with `BlockOut::FRAME` and `frame_limit_at`; `View::intercept` ends the core's run; the lowering's flush stays on
  every chip; the targets as listed; 6b's two limits stay.
- On the built code (the human, 2026-12-31): the listing's target is at most 2 % for each eager kernel, measured at
  most 1.54 %; the frame's limit stays a limit in its wider form, after a frame written into the registers of a
  peripheral whose access starts a lazy master's transfer, where an unaligned load or a store in a small range can
  differ; and the text of `specs/architecture/` and of `FAILED_APPROACHES.md` as built.
- The three changes in others' tests are approved: the two `Layout` literals name the new field, and the context's
  pinned size is 66 096.
