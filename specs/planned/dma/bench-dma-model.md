# Feature 5b: `BenchDma` in Rust

Status: design note; design read's findings in, decided by the human (2026-12-26). Milestone: [dma](README.md). Builds
on [feature 5a2](eager-engine.md), whose quick path `membench`'s limit needs, and on [feature
3d](dmabench-device.md). The behavior is [bench-dma.md](../../architecture/bench-dma.md)'s. Every `file:line` is at 3ed21a613, whose code
is also 16044720f's. **[M]** marks what the prototype showed ([its results](spikes/eager/results.txt), [its
patch](spikes/eager/bench-dma.patch)), **[E]** an estimate, **[U]** what nobody verified.

## Goal
sim's bench machine has `BenchDma` with its 2D unit, the two `BenchFifo`s with time and a wire, three `BenchCounter`s
whose wraps are requests, `BenchPort`'s burst register, and the first ten interrupt lines into the core. Done when:
- every hand-worked case of [bench-dma.md](../../architecture/bench-dma.md#the-channels-cases) is a unit test and passes;
- the C model's seeded traces replay with every read, line, and byte equal;
- a program takes the ten interrupts 100 to 109, by `WFI` and by `WFE`, at the instants the cases give;
- `membench`'s and `sigbench`'s lines, stored cycles, and ELFs are unchanged;
- the `window` of the row `membench-registers` in `./x bench 3ed21a613` rises by at most 7.5 % (**[M]** 101 967 334
  against 97 513 992, +4.57 %); above that the author stops and reports. The gate only lists a rise, so the author's
  report carries this number;
- a beat allocates nothing, and `./x gate` passes.

Every transfer is eager, the 2D unit's too. Lazy ones are feature 7's, whose observations must equal these.

## What the prototype shows
The channels with lists, circles, bursts, `MARK`, and errors, the 2D unit, the FIFOs, and the lines run on 4b's API
with no change to it, every request by a request line. Against the stepping model of feature 3d's branch at dbbba7487
4 051 traces of 2 295 749 operations give no difference **[M]** ([the generator](spikes/eager/cases.py)): 51 of the
stepping model's own cases, the four of the core in a request's cycle and lines that go backwards among them, and
4 000 seeded ones. In the seeded ones of the channels, three steps in ten are accesses of the core in the cycle of an
arrival, a freed place, or a wrap. Broken variants differ **[M]**:

| Variant | Traces that differ |
|---|---:|
| a line that falls takes no request back | 232 |
| a line that falls takes back a request of an earlier cycle, too | 161 |
| a busy channel holds no wrap | 396 |

Both models are readings of one text, so the C model is still the check that counts. The unit tests of
`sim-model-bench`, [changed as listed](#tests-of-others-that-change), pass on the prototype, 128 of them, with cases
of its own for what no trace holds: the refusals by a target's state, the memories' ends, and the counts **[M]**.

## As built
Nothing had to be cut. 128 traces of 38 783 operations give no difference against the C model, and every hand-worked
case has the specification's values.

| `./x bench d0715481d`, the window | Prototype | As built |
|---|---:|---:|
| `membench-registers`, limit 7.5 % | +4.57 % | +3.61 % |
| `membench-registers-items` | +51.5 % | +40.8 % |
| `membench-registers-timebase` | +6.4 % | +6.4 % |
| `membench-registers-poll-short` | +2.4 % | +1.8 % |
| `membench-registers-config` | -0.4 % | -0.4 % |
| `sigbench`'s mix | | +0.01 % |

The generated code of the 69 is unchanged, and the listing of `BenchCounter`'s quick reads has no push. The gate's ELFs of `dmabench`, which [5c](dmabench-list.md) lists, run on sim
as they are and print 3e's lines, all eleven. Host instructions a beat, or a pixel, under callgrind:

| Kernel | Prototype, its own kernels | As built, 3e's kernels |
|---|---:|---:|
| `periph` | 1 920 | 2 067 |
| `message-irq` | 2 645 | 2 885 |
| `message-poll` | 3 742 | 4 005 |
| `copy` | | 1 369 |
| a pixel of `2d-irq`, of `2d-poll` | | 1 991, 1 742 |

The two columns are of different firmware, so the 7 to 9 % between them is no measured rise. 5a2's loop accounts for 1.6
to 2.9 points of it; the rest isn't separated **[U]**.

What the specification gained after this note, and what differs from the text below:
- **A 2D address is taken modulo 2^32, and a refused beat isn't counted,** nor a block whose status word is refused, as
  the specification has it now; the beats are counted per channel, and `kinds` adds them up.
- **A start without `LIST` begins its block in the callback** of the write, not in a wake-up at its instant. A load needs
  the bus and the check of a block doesn't. So an access later in the same instruction sees the start's error, too, and
  a start costs no wake-up.
- **A descriptor's status word is read first,** then its other four words, and only where `OWN` is 1.
- **`EN` and `START` aren't stored:** the channel's phase and the unit's next cycle tell them.
- **A list of a `REQ` over 7 hears no counter** while it waits at a descriptor. The prototype masked `REQ` to three bits
  there, so a `REQ` of 13 held counter 0's wraps.
- **A source that nobody reads costs no time per item** once 8 are held: only the last lost item is taken in.
- **The cases without a route for a write** run at the RAM's end, where neither a read nor a write has one, since the
  bench machine has no range of the specification's kind.
- **The traces** are 16 scenarios, a unit test each, and 687 KB, not the 200 KB estimated: a channel that ended starts
  again, and each trace ends with every word that its channels may have written. The last scenario, `odd`, is from the
  diff read's wider driver: beats between any two registers and memory, any `SIZE` and `REQ`, a bad `NEXT`, an `AREA`
  with a 0. It costs 65 KB and catches a value written uncut, which no other scenario does.

## The machine
| Item | Is |
|---|---|
| targets | 15 bench peripherals in place of 11: slots 11 (`BenchDma`), 12 (`BenchFifo` 1), 13 and 14 (`BenchCounter` 1 and 2) |
| `Chip::MASTERS` | `BenchDma`, alone |
| `Chip::MODELS` | five more: the two `BenchFifo`s and the three `BenchCounter`s |
| `Chip::CONNECTIONS` | 22 more, 43 in all: [the request lines](#requests), 7; the DMA to each counter, 3; each FIFO to the other end of its wire, 2; ten interrupt lines |
| `CortexMChip::INTERRUPTS`, `LINES` | 110, and `Lines` in the machine's state |

- **`Lines` derives `Eq`,** a trait more on a public type of `sim-model-cortex-m` (`lines.rs:37`), since
  `BenchMachine` has it ([decided](#decisions)).
- **The ten `Interrupt` impls are generic over the chip,** `impl<C: CortexMChip<State = BenchMachine>> Interrupt<C>`,
  as the machine's `Connect` impls are over theirs. `Line<T>` connects only on a `CortexMChip`, and [the test
  chips](#tests-of-others-that-change) need the lines too **[M]**.
- **The modules:** `board/dma.rs`, `board/dma_2d.rs`, and `board/fifo.rs`, `counter.rs`, `port.rs` extended. The two
  FIFOs are one model, the two ends of one wire, behind two targets: an item crosses the wire with its data, which no
  signal carries ([decided](#decisions)).
- **The memories a beat reaches.** A beat into a range that nothing routes neither reads nor writes
  ([beats](../../architecture/bench-dma.md#beats)), but a master can't ask the bus what it routes ([4b](masters.md#decisions)). So the
  model has the machine's memories as a constant, each its base and its size, computed at compile time from the
  description: `DESCRIPTION`'s flash and SRAM, by `Target::base` and `Shape::size`. No number is written twice. A
  refusal that the list doesn't know, one by a target's state, comes back in `answer`, as the text has it.
- **A beat into flash is no error.** The bus routes it, and flash answers a write `Ok` and stores nothing
  (`Flash::write`), so the DMA follows the bus as the core does ([decided](#decisions)). A test compares the list with
  the bus at each memory's first word, its last, the word past it, and the one before it, read and written **[M]**; and
  another, that the list is exactly the description's targets that back bytes.
- **What follows from the state isn't compared.** The models keep the next arrival's instant and the last instant's
  cycle. Neither is state: `BenchMachine`'s `Eq` leaves both out, as `Edges` leaves out its constants
  ([signals.md](../../architecture/signals.md#decisions)). So a read or an ignored write leaves the machine equal, as
  `an_offset_that_names_no_register_reads_0_and_ignores_a_write` asks, which stays as it is **[M]**.

## How a wake-up works
```text
 wake at t ─► channels 0 to 7, the ones that are on ─► the 2D unit ─► plan ─► None
                 │ a load asked for: 5 reads           │ a pixel due      │ each channel's next beat from its request
                 │ a beat due: Read ─► Write           │ 1 to 3 steps     │ the slot: the earliest of all
                 │ a block's end: Write (status), load │
```
A state `doing` names the transfer that `answer` answers: a beat's read or write, a status word, the word `k` of a
descriptor, a pixel's foreground, background, or output.

| Case | On 4b's API |
|---|---|
| a beat | `Step::Read(SRC)`; `answer(value)` counts, advances `SRC`, returns `Step::Write(DST)`; `answer(0)` advances `DST` and sets the flags |
| a refused read, a refused write | `Err` in the one or the other state; what stays differs as the text says |
| a status word refused at a block's end, by its target's state | `ERR` without `DONE`, and no block counted ([decided](#decisions)) |
| a 2D address | modulo 2^32 at each step, so a line may go backwards |
| a register in the window | a word transfer, the value cut or extended by the model |
| a burst | `BURST` + 1 wake-ups, 4 cycles apart |
| a block's end in a list | one wake-up: the beat, the status word, `DONE`, then five reads |
| a start | the callback of `CTRL` sets the slot at its own instant; the load and its errors run before the core's next instruction |
| `COUNT`, `SRC`, `DST` | plain fields: every beat up to an access's instant has run before it |
| a line | an `Output<Level>` per channel, set only where the level changes |

**The order at one instant** needs no code: the models' wake-ups, the edge, with the waves of their lines; then the
master, the lower channel first by its loop; then the core.

## Requests
```text
 BenchFifo 0, 1 ── item: Level ───┐                                    ┌─ a rise: a beat at t + 4 for each idle channel on it
                ── place: Level ──┼─► the DMA's inputs ─► a reaction ──┤  a fall: takes back a request of the same cycle
 BenchCounter 0, 1, 2 ── wrap: ───┘                                    └─ a pulse: a beat at t + 4, or held, or `OVR`
          ▲          Pulses
          └── listens: Level ── the DMA: a channel that is on has this counter as its request
```
| Line | Type | Means |
|---|---|---|
| `item`, per `BenchFifo` | `Output<Level>` | high while `DMAEN` is 1, `READY` is 0, and it holds an item: `REQ` 1, 2 |
| `place`, per `BenchFifo` | `Output<Level>` | high while `DMAEN` is 1, `READY` is 0, and fewer than 8 places are taken: `REQ` 3, 4 |
| `wrap`, per `BenchCounter` | `Output<Pulses>` | a pulse at each reload: `REQ` 5 to 7. An event of the edge, not a level, since nothing takes it back |
| `listens`, per `BenchCounter`, from the DMA | `Output<Level>` | high while a channel that is on has it as its request |

- **A source** sets a line only where it differs, at the end of each of its operations. Its slot is the next instant
  at which one of its lines changes by time alone: the next arrival while it holds nothing, the next place that frees
  while all 8 are taken, and `BenchFifo` 1's idle event. So an item that arrives behind another is no event. While
  `DMAEN` is 0 the lines stay low, and `membench`'s side has none.
- **A counter** has a slot only while a channel listens. Else each reload would be an event in `membench`'s kernels,
  too. On hardware a timer's own register enables its request; `BenchCounter`'s registers are fixed, so the DMA's line
  stands for it.
- **The DMA** keeps, per `REQ`, a mask of the channels that are on, so a line that nobody waits for returns at once.

### Judged after the last access of the cycle
[The text](../../architecture/bench-board.md#the-order-at-one-instant) judges the requests of a cycle after its last access, the core's
too. The beat is 4 cycles after the request, and the lines tell the rest:
- **A rise at r** plans the beat at r + 4 for each channel on that line that is idle. The reaction arms the DMA's slot
  there, after its own instant, where that is earlier than what the slot holds.
- **A fall at a** takes back a planned request whose cycle is a, that is a beat at a + 4 that is its request's first.
  One of an earlier cycle stays. So the last change of the cycle decides, whoever made it: a beat of a lower channel,
  the core, or a write of `CTRL`.
- **At a request's last beat,** a start, or a load, the DMA reads its input's value. High, it plans a request of this
  cycle, which a later fall in the same cycle takes back.
- **Why not the line as it was just before the slot,** as [the test DMA that
  contends](eager.md#the-test-dma-that-contends) has it: `BenchDma`'s request stays from r + 1 on, though the line
  falls before r + 4. The value just before the slot would lose it, and the value just before r + 1 would need a
  wake-up there for each request. The fall's own instant says the same for nothing.
- **What the model remembers of r** is the beat's cycle and that it's the first of its request.
- **A request taken back leaves the DMA's slot** where the rise armed it, at r + 4, since a reaction would have
  to look at every channel to know whether another needs it. So one wake-up there finds nothing due and plans anew; a test counts
  no beat and sees the slot move on **[M]**.
- **Not the planned event that failed before** (`FAILED_APPROACHES.md`, "A DMA's next slot as a planned event"): that
  slot was computed from the sources' state, which moved without a word to the DMA. Here each change of a source
  reaches the DMA as a change of its input, in the wave of the operation that made it, and the slot is only the
  earliest of what the channels hold.

| The core, in the request's cycle r | The line | What follows |
|---|---|---|
| a read of `RX` that takes the last item | `item` falls | the request is taken back; the next arrival raises it |
| a write of `TX` that fills the last free place | `place` falls | the same; the next place that frees raises it |
| a write of `BenchFifo`'s `CTRL`: `DMAEN` cleared, `READY` set | both fall | the same, until another write |
| a read of a counter's `STATUS` | none | the wrap's request stays: `WRAP` is another state |
| a write of a counter's `CTRL` or `RELOAD` | none | the wrap's request stays; the counter's slot is the next wrap from here |
| a write of the channel's `CTRL` that clears `EN` | none | the DMA drops the plan and a held wrap; `listens` falls with the last channel |
| one that sets `EN` | none | the slot at r: a level that is high then is a request of r; the wrap of r was before it |

The same accesses after r move the same lines and take nothing back.

### Held and lost wraps
A pulse finds the channel idle, and is its request; or busy or waiting at a descriptor, and is held; or with one held
already, and sets `OVR` at that instant. A held one is the request at the last beat's instant, or at the load that
ends the wait. No wrap is counted or computed ahead.

### Two rules of the wiring
Authors keep two rules that no type holds ([signals.md](../../architecture/signals.md#invariants-not-enforced-by-types)):
- **The loops settle.** The DMA drives `listens` into a counter, and the counter's wraps come back. A reaction to
  `listens` only moves the counter's slot, and the DMA's reactions to its requests set no output, so a wave ends after
  each. The two FIFOs drive each other by `sends`; the reaction to it sets lines and a slot, and never pulses `sends`.
- **Two changes in one wave commute at the DMA** (`reactions-are-local`). Each channel has one `REQ`, so two lines never
  meet in one channel, and arming the slot takes the earlier of two instants. The tests of the order run on `Swapped`,
  whose list has each producer's connections in the reverse order.

### What moves the slot
The DMA's slot is the earliest beat, pixel, or start of its state, computed after each of its wake-ups; a start and a
rise set it earlier. A request that comes while the master runs is in the channel's state, so no later call can lose
it ([4b's point](masters.md#a-later-call-replaces-a-request-made-at-its-instant)). It is the counterpart of the C
board's kept next event, which must be found anew at each change of a line above.

**The idle event's** slot may be early: a later item only moves the event later, and the wake-up then computes it
again, once per two periods and not per item.

## The 2D unit
Eager: a pixel per wake-up at its instant, with one, two, or three transfers. A read of the output or of `START` sees
exactly the pixels up to it. It costs 1 324 per pixel in a fill and 1 797 in a copy with conversion, the core polling
**[M]**; several pixels between two of the core's instructions share one run's end. The `2d` kernels are about 76 000
of the mix's 1.0 M units **[E]**. Feature 7 makes them lazy, so nothing is tuned here.

## The model's cost
- **Only what is on:** a mask of the channels, never a loop over eight (`FAILED_APPROACHES.md`, "A per-operation loop
  over a model's width").
- **Only levels that change by time are events.** An item behind another, a place beside a free one, and a reload that
  nobody waits for aren't.

- **Arrivals are taken in at the next operation,** with the next one's instant kept (the same file, "An eager FIFO
  model"), and an instant's cycle is converted once for its reactions and its accesses.
- **`READY`'s side of `BenchFifo`** answers before any time is computed, in the callback's line, as `membench` needs
  **[U]**: the gain was seen while the prototype grew, and not recorded.
- **An interrupt line:** a change costs a delivery of about 340 and a hand-over of about 95 **[E]**, beside the run's
  end and the entry. A block's programming, its interrupt, its handler, and the sleep around it cost 8 425, and a beat
  between memories by software 1 191 **[M]**.

At [the study's rates](dma-report.md#what-bears-on-the-concept), with its 3 900 per interrupt and the prototype's
beats **[E]**:

| Kernel | Interrupts a guest second | Cost | Units a guest second | Cost | Interrupts' part |
|---|---:|---:|---:|---:|---:|
| `message-irq` | 9 200 | 36 M | 858 000 | 2 266 M | 1.6 % |
| `periph` | 1 200 | 5 M | 1 120 000 | 2 138 M | 0.2 % |
| `copy`, eager | 18 000 | 70 M | 40 000 000 | 47 000 M | 0.1 % |

`copy`'s units are what feature 7 removes; its interrupts stay.

### `membench`'s rise
The DMA shares `BenchCounter` and `BenchFifo` with `membench`. A target that drives a request line has a slot and
connections, so its accesses test for a slot due and for an output set. The mix of `membench-registers` rises by 4.6
%, under the 7.5 % that the human accepted for an earlier form, which stood at 7.2 %. The limit stays 7.5 %. Against
4b **[M]**:

| ELF | Rise | By |
|---|---:|---|
| `membench-registers-items` | 51.5 % | `BenchFifo` |
| `membench-registers-timebase` | 6.4 % | `BenchCounter`'s reads, 7 instructions more each |
| `membench-registers-poll-short` | 2.4 % | `BenchFifo`'s `STATUS`, polled among the others, and its `CTRL` |
| `poll-long`, `status`, `writes`, `config` | under 0.1 % | they reach neither, or seldom |
| the mix | 4.6 % | |

**The frame of `BenchCounter`'s read is found and gone.** The draft had `timebase` at +25.6 %. The leaf's listing showed
five pushes and five pops: the framework wrote the record between its test of the count and the count, so the compiler
kept the count's call. 5a2 writes the record first ([frames](eager-engine.md#the-quick-path-of-a-watched-target)), and
the listing has no push. The 7 left are the record, the test for a slot, and the test of the wraps' output. The author
shows the listing again in step 1.

**`Chip::COUNTS`** gains counters 1 and 2, eight entries in place of six: a count that isn't listed keeps the frame
([signals.md](../../architecture/signals.md#a-count-at-an-access)).

## The traces
**5b's author writes the driver,** `tools/bench/peripherals/dma_traces.c`, as `sig_traces.c` is, once 3d's C model is
on the branch. It includes the model's files and gives the board a RAM of its own as the bus, at SRAM's base in sim.
Its output is committed as `crates/sim-model-bench/tests/data/dma-traces.txt`, and `tools/bench/test_dma_traces.py`
checks that the two agree.

| Line | Means |
|---|---|
| `trace <scenario> <seed>` | a new machine |
| `S <address> <word>` | a word of memory before the start; any other is 0 |
| `W`, `R <cycle> <offset> <value>` | a register, as `sig-traces.txt` has them |
| `C`, `M <cycle> <address> <word>` | the core's store to memory; its read |
| `L <cycle> <mask>` | the ten lines |
| `E <counts>` | the DMA's 16 counts at the end, [in the C model's order](#the-counts) |

- **Memory on the C side** is only current after the board advances ([what a core
  sees](dmabench-device.md#what-a-core-sees-of-memory)), so the driver advances it to t, before the access, at
  each `C`, `M`, and `L`. sim is exact without that, which is what the trace tests.
- **The end** reads each word that the trace's channels may have written.
- **The scenarios:** a software block, each request, bursts on wraps that are too fast, circles, lists that wait, two
  channels on one FIFO, both FIFOs on the wire, the idle event, stops, errors, and the 2D unit's modes and formats;
  eight seeds of 120 accesses each, about 200 KB **[E]**. A scenario of all eight channels at once finds what the
  others don't.
- **In a request's cycle:** three steps in ten bring the core to an arrival, a freed place, or a wrap, at its instant,
  with one or two of the accesses of [the table above](#judged-after-the-last-access-of-the-cycle). Uniform instants
  hit them too rarely to test the rule.
- **Left out:** a refusal by a target's state, which the C board shows late. So the stop at an error, the refused
  write, and the refused status word rest on [the hand-worked cases](#tests-that-decide-done).
- **The replay is a unit test** under the 300 ms of [the watchdog](../../architecture/testing.md), as `sig-traces.txt`'s
  is, so the milestone's mutation run judges the models by it: 100 traces of 45 299 operations take 0.07 s in a debug
  build **[M]**.

### The counts
3d's C model counts 16 kinds more, `BENCH_BOARD_BEATS` to the beats of channel 7 (`bench_board.h`). sim counts the
same, apart from `BoardEvents`, whose 14 kinds the committed `sig-traces.txt` and `tests/benchmarks/events.rs` hold.
Both items are new and `pub`, for [the human](#open-for-the-human):

```rust
/// What `BenchDma` and the `BenchFifo`s counted (specs/architecture/bench-board.md, "Events").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DmaEvents {
    /// The beats of each channel.
    pub beats: [u64; 8],
    /// The bytes of all beats, a beat's `SIZE` once.
    pub beat_bytes: u64,
    /// The 2D unit's pixels.
    pub pixels: u64,
    /// The bytes of their output.
    pub pixel_bytes: u64,
    /// The blocks that ended with `DONE`.
    pub blocks: u64,
    /// The halves of blocks.
    pub halves: u64,
    /// The beats at `MARK`.
    pub marks: u64,
    /// The idle events of both `BenchFifo`s.
    pub idles: u64,
}

impl DmaEvents {
    /// The counts in the C model's order of its kinds from `BENCH_BOARD_BEATS` on: the beats of all channels, their
    /// bytes, the pixels, their bytes, the blocks, the halves, the marks, the idle events, each channel's beats.
    #[must_use]
    pub fn kinds(&self) -> [u64; 16];
}

impl BenchMachine {
    /// The events of `BenchDma` and the `BenchFifo`s from reset up to `at`, an instant at or after the last operation
    /// (specs/architecture/bench-board.md, "Events").
    #[must_use]
    pub fn dma_events(&self, at: Instant) -> DmaEvents;
}
```

- **Why an instant:** an idle event that no enable waits for has no slot, `BenchFifo` 0's always and `BenchFifo` 1's with
  `IE` 0, so the model notes it at its next operation. `dma_events` takes in what lies up to `at` on a copy, so no
  driver must read `STATUS` first. The test `an_idle_event_without_a_slot_counts_from_its_instant` reads the count at
  the cycle before the event and at the event's own **[M]**.
- **Which side:** the struct and its order are `sim-model-bench`'s, beside `BoardEvents`, and part of its public API as a
  bench library; the models' fields stay private. The C side has `bench_board_events` already.
- **Refusals:** a refused beat is no beat, and a block whose status word is refused is no block, as in the C model.
- **Per channel,** so that 5c can compare the frame's beats of `periph` ([the counts](dmabench-list.md#the-counts)).
- **Not yet compared with the C model's** **[U]**: `E` does that.

## Tests of others that change
Approved by the human, 2026-12-26. All are done in the prototype, and pass **[M]** ([patch](spikes/eager/bench-dma.patch)):

| File | What |
|---|---|
| `crates/sim-model-bench/tests/unit/main.rs:53`, `:180` | 15 bench peripherals and their bases in place of 11 |
| `crates/sim-model-bench/src/board/tests.rs:43` | the slots, 15 in place of 11; the empty ones from 15 on stay as they are (`:360`) |
| the same, `:388-423`, `each_bench_machine_target_s_shape_is_its_model_s` | four shapes more: `BenchDma`'s, `BenchFifo` 1's, two of `BenchCounter`; `super::BenchFifo` (`:409`) becomes the type of a FIFO's window, since the two are one model |
| `crates/sim-model-bench/src/machine.rs:611-650`, the test chip `Swapped` | all 43 connections, each producer's in the reverse order; `MASTERS`; an impl of `CortexMChip`, which the lines need |

Approved by the human after the design read, 2026-12-28: `crates/sim-model-bench/tests/data/dma-traces.txt` joins the
files in `tools/gate/test_scope.py`'s `test_the_bench_machine_s_files_that_a_tool_test_reads_run_the_tool_tests`. Why:
the new tool test `tools/bench/test_dma_traces.py` reads that file.

The cases of `BenchFifo` with `READY`, of `BenchCounter`, and of `BenchPort` stay word for word.

## Tests that decide "done"
- **The hand-worked cases,** in `board/tests/dma.rs`, `dma_2d.rs`, and the files of the three others, on `BenchMachine`
  with their RAM at SRAM's base. The cases of a range that refuses writes run on a second test chip, `Refusing`: the
  machine's description with an SRAM that refuses each write of its last 4 KB, so the list of memories doesn't know it.
- **The cases that no trace makes:** a refused write leaves the read's effect; a refused status word; a stop that
  drops a beat already planned; an `...OFF` near 2^32; each memory's ends against the bus; a request taken back.
- **The traces,** and the order-free chip `Swapped` with the new connections reversed.
- **On a core:** a program per line that sleeps, by `WFI` and by `WFE`; `COUNT` and the buffer read in a loop while a
  channel runs, equal at every slicing; code that a beat overwrites; a beat into the DMA's own registers, an error.
- **No allocation** in a warmed run of two channels on the wire with their interrupts.

## Risks
- **The `membench` mix** has 2.9 points to its limit, and rests on [5a2's quick
  path](eager-engine.md#the-quick-path-of-a-watched-target): with 5a1 alone the mix rises by 15.1 % **[M]**.
- **A line that a source forgets to set** leaves the DMA asleep, or with a request that is gone. Each operation of a
  source ends in the one function that sets its lines and its slot, and the traces make each access of [the
  table](#judged-after-the-last-access-of-the-cycle).
- **`Lines`** holds 480 inputs, which every copy of the machine copies; the tests that split runs copy it often
  **[U]**.
- **The size** is one author's: the prototype has about 1 000 lines of models and wiring. The clean cut is the 2D unit.

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| the master, the lines, the wire, the idle event | nothing |
| the request lines, and `listens` | nothing |
| the traces' driver and its test | nothing; `sig_traces.c` stays |

It deletes the limits of `bench-board.md` that name the missing line, wire, request, and source.

## Steps
1. `BenchCounter`'s wraps, the FIFOs with their lines, `BenchPort`, their cases; `./x bench`, and the listing of
   `BenchCounter`'s read.
2. The channels without lists, the lines; the program on a core. Then the lists, then the 2D unit.
3. The driver and the traces. `bench-peripherals.md` and `bench-board.md` say what sim has.

## Decisions
The human's, 2026-12-26 but where a date says otherwise.
- A model's state is internal: no model reads another's, and models interact through the bus and through connections
  alone. So `BenchDma` takes its requests by request lines. It reverses the decision of the same day that it reads its
  sources. Why: there is one common way to write a peripheral, and the benchmark pays what a chip's DMA model pays.
- 5b follows 5a, now 5a2, and only its traces wait for 3d. Why: the registers are specified, and the model needs the
  framework's leaves.
- `membench-registers`' mix may rise by 7.5 %; above it the author stops and reports. Why: the peripherals are shared,
  not copied, and the kernels that carry it reach the two that drive request lines.
- A request is judged after the last access of its cycle, the core's too. Why: on hardware the core's access comes in
  the cycle after the edge, and the DMA sees a request only from its next slot.
- `BenchDma`'s channels don't contend, and it has eight, with a line each (2026-12-25). Why: firmware's patterns are
  paced by peripherals, and a flight controller runs about ten channels.
- The bench peripherals are extended, not copied, a module each; interrupts 100 to 109; a refused write leaves the
  read's effect; no chip's DMA in this milestone (2026-12-19, 2026-12-25). Why: [the milestone's
  decisions](README.md#decisions).
- The two `BenchFifo`s are one model behind two targets, the two ends of one wire. Why: a wire's two ends share its
  contents; two models would need a signal type that carries an item's data, which nothing else needs.
- A DMA's write into flash is no error: the DMA follows the bus, as the core does. Why: the bus routes it and answers
  `Ok`, and a list of its own would say another thing than the bus.
- A descriptor's status word that its target's state refuses at a block's end sets `ERR` without `DONE`. Why: a list's
  reader takes `DONE` for a word that is there. 3d's specification, stepping model, and C model have the rule.
- `Lines` derives `Eq`, and the tests of others change as [listed](#tests-of-others-that-change). Why: `BenchMachine` has
  `Eq`, and each test states the machine's old size.
- The counts are per channel for beats. Why: `periph`'s frame is a channel beside two endless tables.

## Open for the human
`DmaEvents` and `BenchMachine::dma_events`, [as above](#the-counts).
