# Feature 5a1: the cost of an eager unit, inside the bus

Status: design note; design read's findings in, decided by the human (2026-12-26). Milestone: [dma](README.md). Builds
on [feature 4b](masters.md) and [feature 4c](faulted-load.md). Concept: [lazy or eager](concept.md#lazy-or-eager).
Every `file:line` is at 3ed21a613, whose code is also 16044720f's; `memory.rs` is `crates/sim/src/memory.rs`,
`master.rs` is `crates/sim/src/memory/master.rs`. **[M]** marks what the prototype showed ([its
results](spikes/eager/results.txt)), **[E]** an estimate, **[U]** what nobody verified. Costs are host instructions
under callgrind.

## Goal and split
A transfer with a register on one side runs each unit at its instant, exactly, at a cost that makes firmware's DMA
fast. Feature 5 is four authors' work, a note each:

| Part | Note | Builds on | Starts |
|---|---|---|---|
| 5a1: the cost per unit inside the bus, and the DMA whose channels contend | this file | 4b, 4c | now |
| 5a2: the sleeping core, the quick path of watched targets, `READS_CHANGE` | [eager-engine.md](eager-engine.md) | 5a1, 4c | after 5a1 |
| 5b: `BenchDma` in Rust, its lines, its traces | [bench-dma-model.md](bench-dma-model.md) | 5a2, since `membench`'s limit needs it; 3d | the model with 5a2's end |
| 5c: `dmabench` in the benchmark list, the rates | [dmabench-list.md](dmabench-list.md) | 5b, 3e | after both |

**5a1 is done when:**
- a unit of the test master costs at most 910, against 989 ([907 as built](#as-built), **[M]** 893, [measured
  so](#how-its-measured));
- a chip whose masters write on both sides of code in RAM flushes nothing;
- the generated code of all 69 benchmarks is unchanged, no window rises by over 0.1 %, and `sigbench`'s mix falls by
  12 % or more (**[M]** 14.1 %);
- the test DMA that contends gives its hand-worked schedule at every slicing;
- no stored cycle, trace, or ELF changes, and `./x gate` passes. No `unsafe` code changes, so memcheck isn't asked.

**The feature's speed target** is checked in [5e](master-outputs.md#how-its-measured) on feature 3e's kernels: the
window's instructions over the beats moved. A unit is one paced by a **request line**, a connection from its source into
the DMA, as a chip's DMA has it.

| Kernel | First form on 4b **[M]** | After 5a1 **[M]** | After 5a2 **[M]** | Target **[E]** |
|---|---:|---:|---:|---:|
| `periph` | 3 396 | 2 298 | 1 912 | 2 000 |
| `message-irq` | 4 330 | 2 876 | 2 636 | 2 800 |
| `message-poll` | 5 843 | 4 102 | 3 733 | 3 900 |

- **The kernels measured** are the prototype's ([firmware.txt](spikes/eager/firmware.txt)), of the shape of 3e's, not
  3e's. So the targets stay **[E]** until 3e's kernels exist. The window holds everything: the core's own work, the
  interrupts, the polls. 5b's review added 5 to 9 to a beat in the models **[M]**.
- **Against the form that is no longer an option,** in which the DMA read its sources' state: that one stood at 1 444,
  1 320, and 2 423 **[M]**. Request lines cost 32 % more in `periph`, twice as much in `message-irq`, and 54 % more in
  `message-poll`. The difference is what a chip's DMA pays: an arriving byte is an event of its own, and each byte
  moves four levels.

### How it's measured
The author runs both, before and after, and records both results in the report:

| What | Command |
|---|---|
| a unit of the test master | [beats.patch](spikes/eager/beats.patch), the example `beats`; `./x cargo build --release -p sim-model-bench --example beats`; `valgrind --tool=callgrind --smc-check=all target/native/release/examples/beats 5000`, then `15000`: the difference over 10 000. The patch isn't committed |
| the benchmarks | `./x bench 3ed21a613` |

## Where a unit's instructions go
The 989 of 4b are the toy's: one master, no connection, a model of three fields, an awake core. **[M]**:

| Part | Instructions |
|---|---:|
| the waking: `wake_through` with the master's two functions | 278 |
| two transfers at their leaves | 153 |
| `TrackedBus::wake`, the record's test among it | 71 |
| `Table::of`, once per transfer (`master.rs:263`) | 52 |
| the run's end and the next start: the loop of `run_until` and the engine built into it | 263 |
| the cache's probe, the stubs with the code, the key check, the state's answer | 172 |

A byte of `message-irq` on the bench machine is two beats and this:
```text
 r       the item arrives: both FIFOs wake ─► `item` rises, `place` rises ─► one wave, two reactions: two beats at r + 4
 r + 4   the DMA wakes ─► reads RX ─► `item` falls ─► a wave, a reaction ─► writes the RAM
                       ─► reads the RAM ─► writes TX ─► `place` falls ─► a wave, a reaction ─► the slot
```
Per beat, half of that, after the cuts **[M]**:

| Part | `message-irq` |
|---|---:|
| the wake-ups, the agenda, and the calls of the master | 704 |
| the deliveries of the levels: waves, commits, and what the reactions left set | 448 |
| the transfers' leaves | 227 |
| the DMA's model: its three calls, its reactions, its plan | 571 |
| the FIFOs' model: arrivals, levels, slots, the registers | 534 |
| the clock's conversions, and the core's own work | 157 |

## The cuts
Each was built and measured on top of the one before; after each, the traces replay with no difference **[M]**. All
lie behind 4b's signatures: `Chip::MASTERS`, `Master`, and `Step` stay as they are. Cuts 2 and 9 touch the engine's
run loop and its `unsafe` code, and are [5a2's](eager-engine.md).

| Cut | Mechanism | `periph` | `message-irq` | `message-poll` |
|---|---|---:|---:|---:|
| | the first form | 3 396 | 4 330 | 5 843 |
| 1 | a master's functions and connections are constants | 2 749 | 3 728 | 5 247 |
| 2, in 5a2 | a sleeping core's wake-ups run without the engine | 2 308 | 3 445 | 5 294 |
| 3 | a watched leaf for a wired target, which delivers only where an output was set | 2 304 | 3 443 | 4 989 |
| 4 | each store is tested, not one range per wake | 2 237 | 3 409 | 4 888 |
| 5 | a wave holds the connections whose output was set, no others | 2 060 | 2 947 | 4 413 |
| 6 | a model's function, target, and connections are constants, too | 1 979 | 2 875 | 4 340 |
| 7 | a wave is as many words as the chip's list needs | 1 930 | 2 737 | 4 199 |
| | the models ([5b](bench-dma-model.md#the-models-cost)) | 1 934 | 2 658 | 4 115 |
| 8 | one descent of the agenda per instant | 1 911 | 2 641 | 4 096 |
| 9, in 5a2 | the quick path for every watched target that backs no bytes | 1 909 | 2 641 | 3 717 |

The rows are the first round's. The design read's findings then changed 2, 4, 7, 8, and 9: the last forms of all nine
stand at 1 912, 2 636, and 3 733.

### 1 and 6: constants
`called` (`master.rs:223`) takes its functions and its connections' range by a run-time slot, and `wake_instant`
(`memory.rs:1763`) does so for a model. The wake-up becomes a function per master and per model, picked by the slot
from a table that the compiler builds, as the leaves are by route. So the calls are direct, and the check of an output
is two loads and a compare. The page table comes from the bus, with no `Table::of` per transfer. A model's emptied slot is written without a
walk of the tree; the walk comes once, after its function.

### 3: a watched target's leaf
A target with connections always takes the general, cold path (`memory.rs:1950`, `:1963`), whose first and last work
is for a wake-up due and a delivery. Both are rare. The new leaf tests the agenda's `moved`, one load, runs the
callback, and tests the target's outputs. Only where one was set does it call the delivery, out of its line. It
delivers after the callback and before the fault, as `watched_general` does (`memory.rs:2442-2451`).

**`sigbench` gains by this cut:** its mix falls by 14.1 %, its kernels by 7.8 to 16.8 % **[M]**. What 5a2 adds is
[its own](eager-engine.md#the-quick-path-of-a-watched-target).

### 4 and 8: one loop of wake-ups
`TrackedBus::wake` tests one range over all that a `Bus::wake` stored (`memory.rs:1466`,
`crates/sim-engine/src/code.rs:165`). Two buffers with code in RAM between them then flush the cache at every unit:
10 000 requests, 10 000 flushes, 80 000 instructions each **[M]**. Instead the bus names each transfer's stores, and
those of each instant's models, to a function of the caller's, which tests each against the code's ranges: no flush,
and 1 to 3 % less per beat **[M]**.

There is one loop, `wakes`, in the place of `wake_through`'s body and of `Bus::wake`'s. It takes that function, and
its callers differ in it alone:

| Caller | What its function does with a store |
|---|---|
| `Bus::wake_each`, which `TrackedBus::wake` calls | hands it on: tested against the code at once |
| `wake_through`, inside an access, cold | joins it into the access's record, since an answer carries one. It is rare, and right |
| `Bus::wake`, for host code and the bus's own tests | joins it into the record that `Bus::changed` answers, as today |

**One descent per instant (cut 8).** The loop asks the agenda for the first slot due at its head's instant
(`Agenda::first_at`), which is a model's if any model is due, since the models' slots come first. Today it asks twice:
`master::due_at` descends to tell a master from a model, and `wake_instant` descends again for the model it wakes.
Now the loop hands the slot found to `wake_instant`, whose first round takes it; each later round descends, since a
wake-up may have changed the slots. A master's rounds pass none. `master::due_at` goes.

### 5 and 7: the waves
- **What a wave commits.** After a reaction, the next wave takes every connection from the reaction's target
  (`memory.rs:1673`), and the first takes every one from the woken model's. The DMA has twelve, so each change of a
  level committed twelve that hadn't moved. Now each function marks which of its target's outputs were set, a bit each
  ([past 64, a shared one](#as-built)), and a wave holds those. Where none was set, no wave follows.
- **Exact because** only a set output can change an input (`output-changes-by-set`), which the bus relies on after a
  callback already (`memory.rs:1551`). `Bus::new` and `Bus::drive` still commit every connection.
- **A wave is `[u64; W]`,** and the delivery is one generic function, `waves::<C, W>`, for both sizes: 1 for a chip of
  at most 64 connections, `WORDS`, 16, for any other, picked by the compiler. A wave is a value: the commit takes bits
  out of it, and the reactions fill the next. So nothing is cleared between waves, and the toggle between two sets
  goes. The bench machine will have 43 connections.
- **Against a form of its own for one word** it costs nothing that counts: a beat moves by +3, -5, and +16, a unit of
  the test DMA by about 1 % **[M]**.

### A line that nobody waits for
| Case | Cost |
|---|---|
| a source whose requests are off | none: its lines stay low, and it has no slot for them |
| a level that stays | none: the source sets an output only where it differs, so nothing is delivered |
| a counter no channel waits for | none: it has no slot. The DMA tells it by a connection back, a `Level` that is high while a channel that is on has that counter as its request |
| a FIFO with `DMAEN` whose channel isn't on, or is on another request | the levels are delivered, and the reaction returns at once. An item that the core takes from it costs 2 834 more, its arrival's wake-up and the run that this ends among them **[M]** |

The last could go the counter's way, by a connection back to each FIFO. No kernel of the study leaves a FIFO so, and
each start and end of a channel would then deliver one change more, so it isn't built.

### What isn't taken
| Candidate | Result | Why not |
|---|---|---|
| a step that reads and writes, `Step::Copy` | no gain, on the earlier form: 1 593, 1 360, 2 950 against 1 571, 1 357, 2 947 **[M]** | what it saves in calls it spends in the larger step. So the public API has no reason to change |
| one count of sets for all outputs of a model | about 150 a beat **[E]** | the twelve compares after each call and reaction would be one. An output knows only itself, so a model would hold its outputs in a type of the framework's: public API |
| a request published ahead: a line whose value is the instant at which the request rises next | not measured **[U]** | not now (the human, 2026-12-26): [the next candidate](#the-next-candidate) |
| units left undone while an awake core can't see them, run at its next access | at most the run's end, 435 per wake-up, under 10 % of `message-poll` **[E]** | a plain access of the buffer must see every unit before it, and generated code makes it with no call. So it needs [feature 6](README.md#features)'s watch on the buffer. Left to feature 7 (the human, 2026-12-26) |
| running units before their instants | none | an access of the core before a unit's instant changes what the unit reads |

### The next candidate
A request line whose value is the instant at which the request rises next, in place of a level. It comes back only if
feature 3e's kernels miss the per-beat targets.
- **What it would save:** the wake-up of the source at each arrival, freed place, and wrap, with its wave. In
  `message-irq` that is one instant, two wake-ups, and two of the four changes per byte. The bound is the distance to
  the form that read the sources' state, which had no such wake-up and no change at all: 1 321 a beat in
  `message-irq`, 465 in `periph`, and 1 294 in `message-poll` **[M]**. How much of it such a line reaches is **[U]**.
- **What it needs:** a fourth value type of signals, public API, against [their first
  decision](../../architecture/signals.md#decisions), that a signal isn't a waveform known ahead.

### As built
The author's measurements, in the prototype's way ([how](#how-its-measured)):

| | On 4b | **[M]** | As built |
|---|---:|---:|---:|
| a unit of the test master | 989 | 893 | 907 |
| the contending DMA: one source | 2 621 | 2 065 | 2 020 |
| two, a slot left over at times | 2 366 | 1 867 | 1 827 |
| two, every slot used | 2 309 | 1 825 | 1 786 |
| `sigbench`'s mix | | -14.1 % | -14.4 % |

**The 14 more a unit of the test master** are three parts. The table by slot is a real call, where the prototype's
`match` of four arms folded into its caller on a chip of one master: +53. The page table comes from the bus, not from
`Table::of`: -26. The transfers' leaves cost 13 less.

Four things differ from the text above, and no result changes by them:
- **A range of more than 64 connections shares bits.** A set of a target's outputs is one `u64`, so connections 64 apart
  have one bit, and a wave can hold one whose output wasn't set. Right, since its commit finds the value that its input
  holds and takes it out of the wave. It is a limit that bounds cost, not correctness: a commit more for each that
  shares a set bit. A range of at most 64 is exact.
- **A reaction marks the next wave itself,** and doesn't answer the bits. Right, since it marks the same set, from the
  same constant range, and nothing reads the next wave before the last reaction of this one.
- **A read of any watched target makes its listed count's constants,** not only one of a wired target. Right, since the
  constants give the count that the instant gives; without them the count is only slower.
- **Where the region is shorter than the layout,** a bug of sim that no run reaches, a watched producer that backs no
  bytes has run its callback before its access faults. Right, since no input changes, as before; its leaf asks for no
  region, and a test for it on each access would cost every such target.

## The test DMA that contends
In `crates/sim/tests/unit/contended.rs`, on a toy chip with no core: three channels, one access per slot of 100 ps
over the whole controller, a read and a write a slot each, the channels in turn. Channels 0 and 1 each wait for a
source, whose **request line**, an `Output<Level>`, is high while it holds an item. Channel 2 copies memory with no
request. It has the rules of GPDMA-050 (one access per slot), GPDMA-051 (a read, then a write), and GPDMA-072 (a rise
at t is seen from the next slot) in `specs/hardware/stm32-periph/gpdma/spec.md`; the turns stand in for the arbiter,
and it is no model of that DMA.

```text
 source's wake-up at t: an item ─► Output<Level> high ─► the connection ─► the DMA's input ─► the reaction arms
                                                                                              the slot after t
 the DMA's wake-up at a slot s: each channel's line as it was just before s ─► the next in turn: one Step
        answer: the read has lowered the line, or not ─► plan: s + 100 where a channel is ready there, else none
```
- **The controller is one `Master`.** A wake-up is a slot: `wake` picks the channel and returns one `Step`; `answer`
  keeps the value read, sets the slot, and returns `None`. A channel's start or stop changes the choice from the next
  slot on, so nothing is planned anew.
- **The reaction** runs in the source's wave and gets the view of the DMA's target, which holds the master's slot. On
  a rise it arms the first slot after t, but only where the slot is empty: one that is set lies no later, and a
  reaction that replaced it would lose the access due at t. A fall does nothing.
- **A wake-up that finds no channel ready plans again.** Its slot may have been set for a request that a fall took
  back since, and a line that rose at the slot's own instant armed nothing, since the reaction found the slot set. Its
  level counts from the next slot, so the plan arms that one. Without the plan the request is lost.
- **4b's rules:** a reaction may set the slot at its instant or after it, which its debug check asks
  (`memory.rs:1662`). This DMA arms after it, by its grid, and so does [`BenchDma`](bench-dma-model.md#requests), 4
  cycles later. A reaction that arms at its instant is in 4b's own tests.
- **The order at one instant.** At a slot's instant the source's wake-up and its reaction come first, then the master,
  then the core. The DMA must not see a rise of that very instant, so it reads the line by `Input::sample(s)`, the
  level from just before s. An access of the core at the instant at which an item arrives comes after both and lowers
  the line, and the next slot's sample is low. So a request is judged after its cycle's last access, with no code for
  it.
- **Hand-worked:** with items at 300, 550, and 800 for channel 0 and at 550 and 1 050 for channel 1, and channel 2
  started at 650, channel 0 reads at 400 and writes at 500 while alone; while all three contend, it reads at 800 and
  writes at 1 100. Four more cases:
  - a line that rises at a slot's instant waits for the next slot;
  - an item that the core takes at its instant leaves no request;
  - the core takes the item of 300 at 300, and the next arrives at 400, the very slot that was armed: the read is at 500
    and the write at 600;
  - a count of 0 written at 850 stops channel 1 between its read and its write: its slots go to the other two from 900
    on, and its line, high from 1 050, asks nobody.
- **All six tests pass on 4b as it is,** and the schedule in steps of 1, 37, 100, 101, and 250 ps **[M]**
  ([patch](spikes/eager/contended.patch)).
- **Feature 7 reuses** the chip, its schedule, and its expected instants as the oracle for lazy channels, whose plan
  does change where another starts or stops.

**What a request by a line costs here,** per unit of a read and a write in two slots, the wake-ups alone **[M]**
([patch](spikes/eager/requests.patch)):

| | On 4b | After the cuts |
|---|---:|---:|
| one source | 2 621 | 2 065 |
| two that contend, a slot left over at times | 2 366 | 1 867 |
| two that contend for every slot | 2 309 | 1 825 |

## The open points of 4b and 3d
| Point | Answer |
|---|---|
| a later call replaces a request made at its instant ([masters.md](masters.md#a-later-call-replaces-a-request-made-at-its-instant)) | the model's, not the bus's: a master keeps its requests in its state, and one function sets the slot, to the earliest of them. A reaction then notes the request, in the state or as the level of its input, and arms the slot only where that moves it earlier; no call can lose it. The bus keeping the earlier of two would stop a master from moving its slot later |
| `READS_CHANGE` | [5a2](eager-engine.md#reads_change): resolved |
| one range for a wake's stores | [cut 4](#4-and-8-one-loop-of-wake-ups): resolved |
| the kept next event, and the order at one instant | [5b](bench-dma-model.md#requests): the agenda keeps it; what moves it is listed there |
| who writes the seeded traces | [5b](bench-dma-model.md#the-traces): its author, a C driver on 3d's model |

## Public and crate API
No public signature changes, and the texts of `Master` and `Bus::wake` stay as 4b has them. One crate interface
between `sim` and the engine is new, `#[doc(hidden)]` as its neighbors are:

```rust
impl<C: Chip> Bus<C> {
    /// [`Bus::wake`] whose record stays empty: the stores of each transfer and of each instant's models go to `stored`,
    /// each their own range. A crate interface.
    #[doc(hidden)]
    pub fn wake_each(&mut self, through: Instant, stored: impl FnMut(Range<u64>));
}
```

5a2 gives it [a second bound](eager-engine.md#public-and-crate-api). Within `sim-engine`, `Code::stored` becomes
`pub(crate)`.

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| a function per master and per model | the run-time slot in `master::wake`, `called`, and `wake_instant` |
| the watched leaf of a wired target | `read_general` and `write_general` as its only leaf; they stay for a slot due |
| which outputs an operation set, as bits | the whole range of a target's connections in `react_wave` and `wake_instant` |
| the wave as a value of `W` words | the two sets that took turns, their clearing, and the toggle |
| the stores named one by one, one loop | the range over a wake in `TrackedBus::wake`; the second loop; `Code::woke`; `Woke::join`; `master::due_at` |

## Invariants
- **`output-changes-by-set`** ([signals.md](../../architecture/signals.md#invariants-not-enforced-by-types)) gets a
  larger reach: a wave holds only set outputs, also after a reaction and a wake-up. A model that changed an output's
  value without `set` would lose the change there, too. Only `Output::set` and `pulse` can, by the type.
- **`wake-moves-on`** keeps its assertion in the function per master: a call that changes its master's slot sets it
  after its instant or empties it.

## Tests of others that change
**The unit test,** approved by the human, 2026-12-26: `crates/sim/tests/unit/agenda.rs`, before the read at `:313`, gains one line,
`bus.end_run_at(ps(5_001));`. Every expected value stays, and so does `:309`. The test's last access lies at the run's
end itself, 5 000, where no core's access does; the general path hid that. The new line sets the end past it, after
the write at `:310` that must end nothing has run **[M]**.

**19 compile-test snapshots,** approved by the human, 2026-12-27, after the design read: in
`crates/sim/tests/compile/fail/`, the 15 `chip_*.stderr` that hold the notes, and those of `connection_from_no_target`,
`connection_to_no_target`, `connections_out_of_order`, and `too_many_connections`. Each error, its message, and its
assertion stay. What changes is rustc's trailing notes, "erroneous constant encountered", which quote source lines of
`memory.rs`: the choice of a watched leaf, which loses its arm for a wired target (cut 3), and the reaction's lookup of
its consumer's connections, a constant now (cut 5).

With it, the unit and documentation tests of `sim`, `sim-engine`, `sim-arch-armv8m`, `sim-model-cortex-m`, and
`sim-model-bench` pass on 5a1's part of the prototype **[M]**; the two that fail there test 5a2.

## Mutation skips
| Skip | What becomes of it |
|---|---|
| `memory.rs:1638`, `:1639`, `:1642`, "a stale bit commits an input that didn't change" | the three go with the clearing, and so do those at the waves' first values, `:1764` among them: a wave no longer ends at the list's words, so a stale bit past the list indexes out of its bounds, and the tests see it |
| `:1670-1672`, on `mark` in `react_wave` | go: `mark_set` runs only where a bit is set, and the tests of the waves see one left out |
| `:1698`, `:1789`, "`moved` already ends the run" | hold here, the first at the loop's `any`, since only an access reads whether the core changed. [5a2](eager-engine.md#mutation-skips) ends that for `:1789` |
| `code.rs:166`, on `Code::woke` | goes with the function; the test of a store below, at, and above the code kills what replaces it |
| `:2276`, `:2301`, "the general path taken where the quick one would do" | hold, for the wired leaf, too |

Whether the new lines need others the milestone's mutation run shows **[U]**.

## Risks
- **A walk left out.** A model's emptied slot leaves the tree above it as it was until its function returned. Nothing
  reads the head in between; a function that did would see the old one.
- **Code size:** a leaf per wired target and per form in place of one call: the example `profile` of the bench machine
  grows from 2.31 to 2.73 MB of code, with 5a2 to 2.79 MB **[M]**.

## Docs that change
`agenda.md` (the leaves, masters' stores, the loop), `signals.md` (the delivery in waves, the delivery's place),
`memory.md` ("Code tracking"), and the rustdoc of `Master` and `Bus::wake` where they say how the stores are recorded.

## Steps
1. The constants, the one loop, and the stores, with the test master's count.
2. The waves; then the watched leaves; `./x bench` after each.
3. The DMA that contends; the docs.

## Tests that decide "done"
- **The waves:** each order of the list, on one chip of 43 connections and one of more than 64, so at both sizes; a
  range that crosses a word's end; a reaction that sets an output, one that sets it back, and one that sets none.
- **The leaves:** a read and a write that set an output, refuse after setting one, store and set, and meet a slot due,
  each against the same chip on the general path.
- **The stores:** buffers on both sides of code that runs: no flush; a write into the code: one. Inside an access, a
  wake-up's stores are in its record.
- **One descent:** two models and two masters due at one instant wake in the list's order, and a model that the first
  wake-up arms at that instant wakes in it.
- **The DMA that contends**, as above; no allocation in any of it.

## Decisions
The human's, 2026-12-26 but where a date says otherwise.
- A model's state is internal: no model reads another's, and models interact through the bus and through connections
  alone. So every DMA of this milestone takes its requests by request lines. It reverses the decision of the same day
  that `BenchDma` reads its sources. Why: there is one common way to write a peripheral, and the benchmark pays what a
  chip's DMA model pays.
- Bringing the cost of a request line down is this feature's work. Why: every chip's DMA has it.
- Feature 5 is 5a, 5b, and 5c. Why: each has its own test, and only 5b's traces and 5c wait for 3d and 3e.
- 5a is 5a1 and 5a2. Why: 5a1 stays inside the bus, and 5a2 touches the engine's `unsafe` code and the run loop.
- The waves have one generic form, no second one for a word. Why: two paths are two things to test, and the one costs
  about 1 % more a unit at most.
- The eager path is the milestone's main speed target, and the cuts stay behind 4b's API (2026-12-19, 2026-12-25).
  Why: about 85 % of firmware's DMA is eager, and the numbers show that no change of `Step` gains.
- The test DMA that contends takes its requests by request lines. Why: as above; it shows the path beside contention.
- A request is judged after the last access of its cycle, the core's too. Why: on hardware the core's access comes in
  the cycle after the edge, and the DMA sees a request only from its next slot.
- An awake core's deferred units are left to feature 7, with feature 6's watches. Why: they save under 10 %, and a
  plain access of the buffer needs a watch to see them.
- The tests of others change as [listed](#tests-of-others-that-change), the snapshots by a decision of 2026-12-27; an earlier edit of `agenda.rs:309` is
  withdrawn. Why: it makes an access that no core makes, and its expected values all stay.
- No request line that carries the instant of the next request, now; it's revisited only if feature 3e's kernels miss
  the per-beat targets. Why: it needs a fourth value type and goes against a decision of `signals.md`.
- The framework supports DMAs whose channels contend, shown on a test DMA (2026-12-25). Why: the U585's GPDMA has one
  access per slot over all channels.
