# Feature 11: lazy transfers

Status: built; drafted in the form that the human asked for on 2026-12-31, "the described form"; the
[questions](#questions-for-the-human) decided by the human ([Decisions](#decisions)), the design read's findings in [The design read](#the-design-read). Milestone: [dma](README.md). Builds
on [feature 9](interceptors-bus.md) and on feature 10, which this note takes as
[interceptors.md](interceptors.md#the-fast-path) and the human's decisions on its note describe it: a set of a range
ends the core's run, and what listing an interceptor costs the eager transfers is fixed there. Every `file:line` is at
024eb720b; `memory.rs` is `crates/sim/src/memory.rs`, `intercept.rs`, `view.rs`, `master.rs`, and `agenda.rs` lie in
`crates/sim/src/memory/`, `lib.rs`, `code.rs`, and `native.rs` in `crates/sim-engine/src/`. **[M]** marks what a
prototype measured or ran ([this form's results](spikes/lazy/described-results.txt), [the first
form's](spikes/lazy/results.txt)), **[E]** an estimate, **[U]** what nobody verified. Costs are host instructions under
callgrind.

## Goal
A transfer between plain bytes runs no code per unit, and nobody can tell. Done when:
- a lazy transfer's host instructions grow with its length only by the copy, and a CPU read of its output at any instant
  sees exactly the units written by then;
- on the bench machine and on the toy chips, a run with lazy transfers and one with every transfer eager make the same
  observations: values read, lines, instants, cycles, memory, and event counts;
- a test DMA whose channels contend, one access per slot over the whole controller, is lazy as it is eager: a channel's
  pace changes where another starts or stops;
- a write by a lazy transfer into translated code takes effect at the core's next instruction;
- `dmabench` prints the same lines on sim, on QEMU with `-icount`, and on Renode, with sim's stored cycles;
- the [targets](#targets) hold, and `./x gate` passes.

**The users:** `BenchDma`, whose channels copy and whose 2D unit computes pixels; and the contending test DMA.

Out: a transfer paced by a request line, a list's blocks, and one whose address stands still. They stay eager.

## The design in short
```text
 a channel starts ──► Transfers::start(plan) ──► plain, a pace, and no conflict?  no ──► eager, as today
                                                    │ yes: the ranges are set
 an access of a range, the model's own functions, host code
                  ──► the bus calls Interceptor::catch_up ──► Transfers::catch_up: how many units are due?
                                                    ├─ a copy: the framework moves the bytes
                                                    └─ else: the model's transform, "units k to k + n"
 a register read ──► the registers at the start, and Transfers::moved
 the wake-ups at half, mark, wrap, and end ──► the units have moved: the flag, the line; at the end Transfers::end
```

The model describes a transfer once. The framework decides lazy or eager, sets and releases the ranges, works out how
many units are due, and moves the bytes of a copy. The model keeps its registers, its flags, and the arithmetic of one
unit where it isn't a copy.

## The public API
In `sim::memory`, for the human to agree. Nothing of feature 9's text changes.

```rust
/// A transfer of one channel as its master describes it at its start.
#[derive(Clone, Copy, Debug)]
pub struct TransferPlan<'a> {
    /// The addresses that its units read, a range per input.
    pub inputs: &'a [Range<u64>],
    /// The addresses that its units write, a range per output; at most 4 ranges with the inputs.
    pub outputs: &'a [Range<u64>],
    /// Its units, numbered from 0.
    pub units: u32,
    /// The instants of its units: unit k is made at edge k ([`Clock::divided`] gives the clock of a start and a period).
    /// None where the master can't tell them; then the transfer is eager.
    pub pace: Option<Clock>,
    /// Whether it copies its one input to its one output, as many bytes a unit: the framework does it. Else the master's
    /// transform makes its units.
    pub copies: bool,
}

/// The transfers of a master, one place per channel, `N` channels, at most 64, in the master's state. The framework moves
/// the units of those that run lazily; the master makes each unit of the others at its instant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfers<const N: usize> { /* private */ }

/// No transfer runs.
impl<const N: usize> Default for Transfers<N>;

impl<const N: usize> Transfers<N> {
    /// Channel `n` starts the transfer `plan`, in place of its last: whether it runs lazily. It is eager without a pace;
    /// where a function of the chip beside an input's write callback reaches its bytes, or another's range stands there;
    /// and where it conflicts with another transfer of the master: one of the two writes a byte that the other reaches. A
    /// lazy transfer that conflicts with it goes on eagerly from here. Eager transfers are started here too. The master
    /// calls it from a wake-up or a callback, with no unit due.
    pub fn start(&mut self, view: &mut View<'_>, n: usize, plan: &TransferPlan<'_>) -> bool;
    /// The transfer of channel `n` is over: at its last unit, or where the master stops it, in the function that takes the
    /// stop. The units that the framework moved; 0 where none runs.
    pub fn end(&mut self, view: &mut View<'_>, n: usize) -> u32;
    /// The units of channel `n`'s transfer that the framework moved: what a register read adds to the registers of the
    /// start. It stays as it was where the transfer turned eager.
    pub const fn moved(&self, n: usize) -> u32;
    /// Whether the transfer of channel `n` runs lazily.
    pub const fn is_lazy(&self, n: usize) -> bool;
    /// The catch-up of the master's [`Interceptor`]: moves every unit of the lazy transfers due at or before `through`.
    /// `transform` makes the units of a channel that aren't a copy, each call the ones after the last call's; it finds the
    /// bytes as they are just before the first of them, and works in the units' order.
    pub fn catch_up(
        &mut self,
        bytes: &mut Bytes<'_>,
        through: Instant,
        transform: impl FnMut(usize, Range<u32>, &mut Bytes<'_>) -> Result<(), BusFault>,
    );
}

impl Bytes<'_> {
    /// Copies the `len` bytes from `from` on to `to`, the lowest first: where the output overlaps what is read later,
    /// that is read as written. A [`BusFault`] where a read or a write there runs a callback or finds no bytes; then
    /// nothing is copied.
    pub fn copy(&mut self, from: u32, to: u32, len: u32) -> Result<(), BusFault>;
    /// Reads the bytes from `addr` on into `into`. A [`BusFault`] as [`Bytes::load`].
    pub fn load_slice(&self, addr: u32, into: &mut [u8]) -> Result<(), BusFault>;
    /// Writes `from` from `addr` on. A [`BusFault`] as [`Bytes::store`]; then nothing is written.
    pub fn store_slice(&mut self, addr: u32, from: &[u8]) -> Result<(), BusFault>;
}
```

| Item | Who uses it | Rejected | Why |
|---|---|---|---|
| `inputs`, `outputs` | the copy, the 2D unit, the test DMA | `AddressRange`; one source and one destination | the model can't give a range the wrong kinds; a blend has two inputs, a list's block a second output, its status word |
| `units` and `pace` | all three | a finish instant; a start and a time per unit in ps | [neither lands on the eager units](#the-pace) |
| `pace: None` | `BenchDma`'s paced channels and lists, the test DMA's channel 0 | no start of an eager transfer | the framework then misses its conflicts |
| `copies` | the copy; the others say no | found from the lengths | a fill or a conversion of equal lengths would be copied |
| `moved` | the register reads of all | the count handed to a callback | a read callback has its model already |
| `end`'s count | all | `moved` before it | one call |
| `is_lazy` | all: what a conflict turned eager | a callback | the model plans its channels after a start anyway |
| `transform` as a closure | the 2D unit, the test DMAs | a trait's method | it borrows the model's fields beside `Transfers`; a trait needs a second function that splits the model |
| `Bytes::copy` | the 2D copy's lines, the test DMA's pairs | slices alone | by slices `copy` took 10 to 22 % more in the first form **[M]** |
| `load_slice`, `store_slice` | the 2D unit's blends, fills, and conversions | slices into the region | a blend in place has an input and the output in one buffer |

The first form's `any_lazy` has no user here, and `View::plain` only the framework.

**What an author writes,** `BenchDma` shortened:

```rust
// The start, in the callback or the wake-up that begins the block:
let plan = TransferPlan { inputs: &[src], outputs: &[dst], units: count, pace: by_software.then(|| at.every(BEAT)), copies: true };
let lazy = self.transfers.start(view, i, &plan);
// The interceptor's entry, with the 2D unit's transform; a DMA that only copies passes `|_, _, _| Ok(())`:
self.transfers.catch_up(bytes, at, |_, pixels, bytes| self.unit.make(pixels, bytes));
// A read of COUNT, and the end or a stop:
self.count - self.transfers.moved(i)
self.count -= self.transfers.end(view, i);
```

## How it works
### The pace
A clock's edges are rounded up to whole picoseconds, and the eager unit is made at an edge. So the framework must count
edges. Over four clocks and 2 640 schedules each, the units whose instant comes out wrong **[M]**:

| Clock | From start, finish, and units | From start and a time per unit in ps |
|---|---:|---:|
| 160 MHz, the bench machine's | 0 | 0 |
| 48 MHz; 120 MHz | 36 % | 72 % |
| 32 768 Hz | 36 to 37 % | 90 % |

From the finish a unit is wrong by 1 ps, from whole picoseconds by more with each unit. That's enough for an access at
the unit's own instant to see the wrong bytes, and the bench machine would never show it. `Clock` exists, holds the
start and the period exactly, and `Clock::edges_through` counts with one division. A model whose schedule is in
picoseconds uses a clock of 1 THz.

### Lazy or eager
A private `View::plain` answers for each range, by the chip's description as constant data, which a catch-up's `Bytes`
has already (`PLACES`, `memory.rs:1431`; `Place`, `intercept.rs:391`):
- the target of the first address, by the route, holds all of the range in its bytes;
- no callback range for an output, none of reads for an input; where an input's target has one of writes, such as a
  flash, the range set is all of the target's bytes;
- no model, master, or connection has the target: a new `bool` of each `Place`, computed by the compiler;
- no interceptor's range that the transfer's own accesses would meet, so two DMAs that read one flash are both lazy.

A chip that doesn't list the master, and a model's test's view (`View::with_wake`, `view.rs:224`), get none: a model's
unit test runs eagerly, and "every transfer eager" is a test chip with no `INTERCEPTORS`.

### Conflicts, and a transfer turned eager
[Two transfers of one master](watches.md#transfers-in-conflict) that reach a common byte, one of them writing it, run
eagerly, from the start of the second. A list's descriptor counts as an output, at its load and at its status word. A
conflict through the master's own registers or through another model's function stays the model's to find.

**The model picks up a transfer turned eager:** its registers still stand at the start, so after each `start` the model
looks for a channel that was lazy and no longer is, adds `end`'s count to its registers, and starts it again without a
pace. In the first form the catch-up has kept the registers, and nothing is to do.

### Registers, flags, and the wake-ups
- While a transfer runs, the registers in the model's state stand at its start, and a read adds `moved`. At the end, at
  a stop, and at a turn the model adds the count to them once, since they outlive the transfer.
- The model plans a wake-up at each unit that sets a flag. The bus catches up before it (`master.rs:228`), so `moved` is
  that unit's number plus one. A wake-up for another channel finds the same count again, so the model keeps the count
  whose flags it has set.
- **A stop ends the transfer in the function that takes it.** A model that only notes it for its wake-up would get the
  unit due at that instant moved before the wake-up, which the eager form doesn't make.
- A circle's lap is a transfer of its own, started again at the wrap.

### Schedules that aren't regular
| Case | How the form serves it |
|---|---|
| a pace that changes where another channel starts, stops, ends, or gets a request | `end`, then `start` from there. Between two changes each ready channel of the test DMA gets every m-th slot |
| a unit held between its read and its write | a unit is half a word: the even ones read into the channel, the odd ones write; whole pairs go by `Bytes::copy`. No lag in the plan |
| a FIFO whose writes lag by another part of the period | the same with units of the common divisor of the two, and a buffer in the model **[U]** |
| a burst per request; a list's blocks | a transfer each, about 1 500 for its start and end **[E]**. `BenchDma`'s stay eager |
| a unit whose instant follows no clock for a while, such as a gap after each line | a transfer per line, each with a wake-up; the first form's arithmetic needs none |

**The contending test DMA** ran 20 000 seeded chips, half of them with slots of 111 1/9 ps: all 2 733 141 slots are at
their eager instant **[M]**, against an eager form that grants slot by slot. Its model took one more rule than the first
form's: a request that changes at a slot's own instant counts from the next slot, so that slot is a round of its own
(seed 60 showed it).

### Translated code under an output
Three rules in the engine, for every interceptor, an author's own too:
1. **At a set** of a range whose reads call (an output), what was translated from it is discarded: `intercept` notes the
   range, and `TrackedBus::wake` (`lib.rs:243`) tests it as a store.
2. **A fetch from such a range** (`Fetching::fetch`, `code.rs:308`) ends the run before the block runs, as [6b
   found](watches-engine.md#fetches-and-the-code-tracking).
3. **While code fetched so is translated, a run is one instruction long,** and before each the bus catches up and tests
   what the catch-up stored against the code. So the instruction at `s` is translated from the bytes at `s`.

Rule 3 replaces "a fetch turns the transfer eager" ([question 2](#questions-for-the-human)). `Bytes` records the hull of
what it stored, for it. `BenchDma` sets its ranges in a register's callback, and a set there ends the core's run by
feature 10.

### `BenchDma`
| Transfer | Kind |
|---|---|
| a channel by software, `SINC` and `DINC` set, aligned, no `LIST`, a circle too | lazy where plain, a copy |
| a channel at a request, or with an address that stands still; a list's blocks | eager |
| a 2D operation whose lines go forwards | lazy where plain, by the transform |

The transform gets pixel numbers and computes the lines, the skips, and the formats itself, up to 64 pixels at once on
the stack; a copy of one format goes line by line through `Bytes::copy`. Of `dmabench`'s ten kernels `copy`, `2d-poll`,
and `2d-irq` become lazy, and no transfer of the other seven.

## The spike
The first form's tree with its model side replaced: [described.patch](spikes/lazy/described.patch) on the three patches
of [its results](spikes/lazy/results.txt). Feature 10 is stood in for in both by [6b's
prototype](spikes/watches/check-every-access.patch), so the kernels' core side rests on it.

**The baseline** is feature 9's code with an interceptor listed that does nothing and the listing's cost fixed by the
shortest way, `made` (`master.rs:302`) forced inline. **(a)** is the first form, **(b)** this one. "(a), same care" is
(a) with its output's range set once, not twice, and with (b)'s pixel loop: neither belongs to a form.

| Window **[M]** | Baseline, eager | (a) | (a), same care | (b) | (b) against (a), same care |
|---|---:|---:|---:|---:|---:|
| `copy` | 1 184.4 M | 8.79 M | 8.36 M | 8.57 M | +2.6 % |
| `2d-poll` | 2 066.6 M | 506.4 M | 498.2 M | 511.4 M | +2.7 % |
| `2d-irq` | 1 229.4 M | 53.3 M | 43.3 M | 42.9 M | -0.8 % |
| the mix | 3 387.3 M | 3 305.3 M | 3 304.2 M | 3 323.9 M | +0.6 % |

**The kernels that stay eager,** in percent over the baseline **[M]**. It's feature 11's own cost with the stand-in for
feature 10, which alone moves them by -1.2 to +0.4 %.

| | (a), same care | (b) |
|---|---:|---:|
| `periph`; `head` | +2.50; +2.27 | +3.38; +3.30 |
| `message-irq`; `message-poll` | +2.08; +1.95 | +2.67; +2.59 |
| `ring-in`; `list`; `ring-out` | +2.00; +1.81; +0.99 | +2.44; +2.31; +1.18 |
| `membench-registers`; `membench-code`; `coremark` | +0.06; +0.31; +0.58 | the same |

- **Where (b)'s eager side costs more,** by function: `BenchDma`'s `go_on`, `answer`, and the register read, which adds
  `moved` **[M]**. Why `go_on` grew isn't looked at **[U]**.
- **An eager unit** costs about 2 050, 2 840, and 4 000 in `periph`, `message-irq`, and `message-poll` **[E]**, scaled
  from the windows, against feature 5's targets of 2 000, 2 800, and 3 900; the listing's cost is in it.
- All 80 benchmarks keep their cycles and their verdicts **[M]**.
- **The code:** `BenchDma` grows by 319 lines, where (a) grew it by 258 **[M]**. What (b) saves, the catch-up's
  arithmetic, is short; what it adds is the pickup of a turned transfer, the count added at an end, and the
  descriptions. The test DMA's part has 179 lines against 122.

### Targets
Against the baseline, once feature 10 has fixed the listing's cost; each rests on a measured row, with room for the
product's code, and feature 10's own part may move them.

| | At most |
|---|---:|
| `copy`; `2d-poll`; `2d-irq` | 10 M; 550 M; 50 M |
| each kernel of `dmabench` that stays eager | +2 %; the prototype has +1.2 to +3.4 %, so the author looks for the rest, and a miss goes to the human with its numbers |
| `membench-registers`; `membench-code` | +0.5 % |
| a chip that lists none | no window by more than 0.25 % |

Whether a chip that lists none holds its target isn't measured **[U]**: the one measured is the bench machine, whose
`BenchDma` changes with the feature.

## Tests that decide "done"
- **Lazy against eager on the bench machine:** seeded operations on four channels and the 2D unit (starts of every form,
  overlaps, circles, lists, wraps, stops, the core's accesses in the buffers and the flash) against the same machine
  that lists no interceptor. The prototype: 20 000 seeds, 859 661 lazy transfers, each lap of a circle one, no
  difference **[M]**.
- **An independent oracle:** the C model's 128 traces and every hand-worked case of `BenchDma` on the listed machine
  **[M]**; and `dmabench`'s expected lines, which are computed without a DMA, stored cycles, and event counts.
- **The enumeration:** feature 9's cells with `Transfers` in place of the test DMA's own choice and catch-up **[M]**,
  but for the cells whose range holds a register, which isn't plain; and the 52 pairs on an output in a target with a
  model, moved here, on a target whose model only wakes and has no callback.
- **Channels that contend:** [the seeded chips](#schedules-that-arent-regular) **[M]**, and by hand `contended.rs`'s
  schedule with a second copy that starts and stops.
- **The pace:** a unit's instant against `Clock::edge` at 48 MHz and 32 768 Hz.
- **Code in an output:** programs that call a function while a transfer rewrites it, whole and in slices: 20 000
  programs, 590 004 lazy transfers, no difference **[M]**; and a loader's case, code first run after the end.
- **A fetch past a stale halfword,** 6b's reproducer [fetchend.rs](spikes/watches/fetchend.rs): the output ends at a
  RAM's last halfword, which holds the first half of a 32-bit instruction until a copy that goes down writes it first;
  the core branches there after 0 to 79 NOPs, whole and in slices. Decoding the stale halfword must raise no fault that
  the eager run doesn't have. Ported: 240 runs, no difference; with the fault raised at once it fails **[M]**.
- **The worst cases no firmware has:** a buffer on the stack's page, with exception frames in it; reads of a 2D output
  at each pixel's instant.
- **NimBLE's CCM** ([the study](dma-report.md#the-milestones-questions)), on two masters: one writes the source at a
  radio's pace while the other copies it lazily; the core polls a byte of the output, writes over it, and reads its
  head.
- **Each rule left out** fails a test: this form's do **[M]**
  ([described-leave-outs.sh](spikes/lazy/described-leave-outs.sh)); those of the shared code did in the first form
  ([leave-outs.sh](spikes/lazy/leave-outs.sh)), but two that need cells by hand: a descriptor's load in a lazy output at
  one instant, and the target with a model.
- **The range set for each input and output:** each condition. **No allocation** once warm.

## Questions for the human
1. **What the framework gives an author.** (a) `Transfers` decides and sets the ranges; the model's own catch-up asks
   its schedule and moves its units. (b) This note's form. Both serve every case that has a user, and both are exact on
   the same checks **[M]**.

   | | (a) | (b) |
   |---|---|---|
   | the author writes for a copy | the catch-up: how many are due, `Bytes::copy`, the registers | the plan, the count in a register read, at an end, and at a turn |
   | for the 2D unit | the same with its pixels | the plan and one pixel range's arithmetic |
   | how far a catch-up goes | the author's to get right | can't be wrong, if the pace is right |
   | what no type checks | plan after a start; the catch-up stops at a flag, and at a stop noted for later | [three rules](#invariants) |
   | a transfer turned eager | plan it again | also add `end`'s count, start it again |
   | a schedule with no clock | any arithmetic | a new plan at each change |
   | public items | a type, 8 functions | two types, 8 functions |
   | host instructions | the reference | up to 2.7 % more in the lazy kernels, up to 1.0 % in the eager ones |

   **Recommended: (b).** How far a catch-up goes, also by a clock whose edges don't lie on whole picoseconds, is right
   in one place for every author, and each of its rules left out fails within 300 seeds. It isn't less code to write,
   nor cheaper: whoever weighs that higher takes (a). (b) keeps the decision that the framework derives the interceptor
   from the transfer description.
2. **Code fetched from an output.** (a) Runs of one instruction while it stands, by the engine alone: exact **[M]**,
   nothing to write for any author, slow, for a case that no firmware has. (b) The decision of 2026-12-27: the transfer
   turns eager, by a new required function `eager` in `Interceptor`, which an author can get wrong. **Recommended:
   (a).**
3. **The eager kernels' cost of this feature,** 1.2 to 3.4 % over the baseline. (a) Accept it, with units 1 to 3 % over
   feature 5's targets **[E]**. (b) A target of 2 %: the author looks for the rest in `BenchDma`'s own functions, which
   nobody has done **[U]**. **Recommended: (a)**, with `go_on` looked at once.
4. **`View::plain` public.** (a) Private: no user but the framework. (b) Public, for an author who writes a lazy model
   without `Transfers`; until then that author keeps `ranges-in-plain-bytes` by hand. **Recommended: (a),** and with the
   first form (b).
5. **A poll of a register that no unit changes.** `2d-poll` reads `START` 628 500 times; before each the bus catches up,
   and the pixels move by twos. If a catch-up could ask whether a read callback alone looks, it could leave the bytes:
   283 M in place of 506 M in the first form **[M]**. (a) Not now. (b) Later the framework does it alone, for reads that
   ask only for `moved`, with no public item **[U]**. **Recommended: (a):** `2d-poll` is under its target.
6. **What of `BenchDma` is lazy:** (a) [the table](#benchdma); (b) lists by software and fixed addresses too, which no
   kernel has. **Recommended: (a).**

## The design read
The described form can be built on the code. Two of its rules failed on the prototype, both reproduced; what the author
builds beyond the text above:
- **A list's next descriptor** is an input of the list block's plan from the block's start, with its source, its
  destination, and its status word exactly 4 ranges; at the load it's too late, since the catch-up before the wake-up
  has moved a higher lazy channel's unit of the same instant. The case as a cell: channel 1 copies onto the next
  descriptor's `DST` and `COUNT` while channel 0's block ends; eager loads `COUNT` 1, lazy loaded 3. The rule: what a
  master accesses at a wake-up's instant is described before that instant.
- **A catch-up goes no further than just before the master's own pending wake-up,** in the bus's one `catch_up`
  (`memory.rs`): `wake_master` empties the slot first, so its own catch-up isn't bounded. Without it a walk of plain
  bytes passes a unit that sets a flag, and the model, which compares counts for equality, loses `HALF` and `MARK`:
  8 words by software, `MARK` 2, one `Bus::read` of the output at cycle 24 with no wake before it, then the wake-ups;
  eager reads `STATUS` 11, lazy read 1. The enumeration runs with it, `Overdue` included.
- **A flash's input widens before the conflicts are compared,** in both directions and for eager plans too; the cells
  go through `Transfers` in both orders of the starts.
- **The 2D unit is lazy** where, beside [the table](#benchdma), an input that shares a byte with the output is the
  output's own pixels in the same format, every address is aligned, and no pixel is an error; each with a test.
- **A plain copy** is one input and one output of equal length, a multiple of the units, whose output doesn't start
  above the input by less than a unit; else `start` answers eager, and the text says so.
- **A transform's fault, a plan of more than 4 ranges, `n` past `N`:** the text says what happens, and none is dropped
  in a release build.
- **The rules that no type carries** are named invariants with their exits and tests, beyond the three: every eager
  transfer is started and ended through `Transfers`; the ranges cover what the units touch; the transform stays inside
  them, in order; a register read adds `moved`; no unit is due at a start. `#[must_use]` on `start` and `end`.
- **The engine's rules:** a fetch's fault in a translation that first met an output raises nothing, the run ends and
  the next fetches again, at each caller of `Engine::faulted`; the runs of one instruction last as the prototype has
  them, until no range stands or the code is discarded, and the text says which; a test of a store that starts a
  transfer over its own instruction.
- **The numbers' base** is the built feature 10 (67ceb2512) with the patch that lists `BenchDma`: the author's first
  step is the profile of the eager kernels there, reported before the rest is built. On the stale base three kernels
  miss 2 % even with the first form's care: `periph` +2.50, `head` +2.27, `message-irq` +2.08 %.
- **Tests and deletions:** the split of `a_master_due_before_an_access_in_a_range` (`cells.rs`); the mutation run is
  feature 12's, the milestone's last; the enumeration's test DMA keeps its own choice and catch-up for the form whose range
  holds a register, so they aren't deleted.
- **Docs:** `access-site.md` or `translator.md` for the engine's rules, the hot path's line in `coding-guidelines.md`.
- **Citations at 67ceb2512:** `memory.rs:1432`, `intercept.rs:429`, `master.rs:307`, `lib.rs:245`.

## Invariants
Feature 9's hold; `Transfers` keeps its `ranges-in-plain-bytes`. New, the author's, by no type:
- **`pick-up-after-start`**: after `Transfers::start` the master plans every channel, and one that it made eager goes on
  from `end`'s count. Exit: a transfer stands still or moves units twice. Tests: conflicts in the seeded runs.
- **`stop-ends-at-once`**: a stop calls `Transfers::end` in the function that takes it. Exit: a unit too many. Tests:
  the enumeration's stops, 11 of its tests.
- **`flags-in-wake-ups`**: the master plans a wake-up at each unit that sets a flag, and sets it once. Exit: a flag
  late, lost, or twice. Tests: `HALF`, `MARK`, and `DONE` in the traces.

## Risks and limits
- **The transform sees one channel at a time,** each up to the instant, not the units of all channels in their order.
  Two channels that share a buffer in the model can't be lazy together; no user has one.
- **The ranges believe the description.** A target whose functions refuse or change an access that its `RANGES` call
  plain, as the test chip `Refusing` does (`machine.rs:874`), would show a lazy unit too late. `Refusing` lists no
  interceptor.
- **Feature 10 isn't built:** the numbers of the lazy kernels and of `membench` hold its stand-in.
- **A lazy transfer into code that runs** is slower than an eager one; by how much isn't measured **[U]**.
- **A buffer across two targets,** a 2D area as one range, and two cores on one bus: [6a's limits](watches.md#limits).
- **Not run:** QEMU and Renode, whose models don't change; a DMA with a FIFO deeper than a word.

## Mechanisms, and what goes
**Added:** `TransferPlan`, `Transfers`, `View::plain` with a `bool` per target, three functions of `Bytes` with the hull
of its stores, and the engine's three rules. **Deleted:** the choice and the catch-up in the enumeration's test DMA.
**Docs that change:** `memory.md`, `agenda.md`, and `bench-board.md` ("`BenchDma` in sim").

## Decisions
The human's are in [interceptors.md](interceptors.md#decisions), [interceptors-bus.md](interceptors-bus.md#decisions),
[concept.md](concept.md#decisions), and [watches.md](watches.md#decisions). Question 2 would replace one of them. The
plan's `done(now)`, `Progress`, and stride of [concept.md](concept.md#a-lazy-transfer) go with question 1 in either
form.
- Questions 2 to 6 (the human, 2026-12-31): code fetched from a lazy transfer's output runs one instruction at a time
  while it stands, by the engine alone, which replaces the decision of 2026-12-27 that the transfer turns eager; each
  kernel that stays eager costs at most 2 % more, (b) of question 3 and not the recommended (a), since `dmabench` has
  no number on `main` for the gate to guard; `View::plain` is private; no catch-up that skips the bytes for a
  register's poll; `BenchDma` is lazy as [its table](#benchdma) says.
- On the design read (the human, 2026-12-31): the 2D unit's three more conditions; `View::is_intercepted` of feature 9
  is deleted with its tests, since `Transfers` decides through the private `View::plain` and nothing else calls it; it
  comes back with `View::plain` public when an author writes a lazy model by hand; the public text says what `start`
  answers for a copy whose ranges don't fit, what a transform's fault and a plan past its bounds do, and has its
  `# Errors`, `# Panics`, examples, and `#[must_use]`. The mutation run moves to feature 12, the milestone's last.
- Two harnesses of feature 9's tests change with `View::is_intercepted`'s deletion (the human, 2026-12-31): the
  enumeration's test DMA in `cells.rs` and `Copier::can_be_lazy` in `seeds/copiers.rs` go through `Transfers`, their
  cells, seeds, expected values, and assertions unchanged.
- On the built code (the human, 2026-12-31): `dmabench`'s own windows rise by 0.28 to 1.71 % with none listed, since
  `BenchDma` itself changed, where the target said 0.25 % for a chip that lists none, accepted, and feature 12
  profiles it; a `Transfers` of more than 64 channels doesn't compile; `Edges::count_at`'s `#[inline(never)]` stays
  until feature 12; `Interceptor::catch_up`'s text gets a sentence on the bound at the master's own wake-up, in
  feature 12; the public text of `Transfers` and `Transfers::start` as built; the text of `specs/architecture/` as
  built.
- The described form, (b) of question 1 (the human, 2026-12-31). Why: how far a catch-up goes is right in one place
  for every author, also by a clock whose edges don't lie on whole picoseconds; up to 1 % more in the eager kernels
  and 2.7 % in the lazy ones is accepted.
