# Feature 5a2: the cost of an eager unit, in the engine

Status: design note; design read's fourteen findings in, decided by the human (2026-12-26). Milestone:
[dma](README.md). Builds on [5a1](eager.md), [as built](eager.md#as-built), and on [feature 4c](faulted-load.md), after
which a faulted access patches no exit. Every `file:line` is at 3ed21a613 but where the text says otherwise;
`memory.rs` is `crates/sim/src/memory.rs`, `native.rs` is `crates/sim-engine/src/native.rs`. **[M]** marks what the
prototype showed ([its results](spikes/eager/results.txt), [its patch](spikes/eager/framework.patch)), **[U]** what
nobody verified. Costs are host instructions under callgrind.

## Goal
Three changes that 5a1 leaves out, since they touch the engine's `unsafe` code or the core's run loop: a sleeping core
pays no run per wake-up, a watched target answers on the engine's quick path, and a master in the list costs loads no
exit. Done when:
- a sleeping core makes no round of its loop per wake-up, [shown by a count](#tests-that-decide-done), and wakes at
  the same edge in one run and in every slicing;
- the generated code of all 69 benchmarks is unchanged on a bench machine that lists a master
  ([listed-master.patch](spikes/eager/listed-master.patch), then `./x bench d9c5a44e6`, 5a1's commit; the patch isn't
  committed);
- `./x bench d9c5a44e6` on the bench machine as it is: `sigbench`'s mix falls by 30 % or more against 4b (**[M]**
  34.8 %), which is 18 % or more against 5a1 as built (about 24 % expected); the two `systick` rows of `irqbench` rise
  by no more than the [0.06 and 0.02 %](#when-the-loop-asks) measured, and no other window rises by over 0.1 %;
- a unit of the test master, whose core is awake, costs at most 950 ([measured as in 5a1](eager.md#how-its-measured)):
  907 as 5a1 built it, and about 938 expected here;
- no stored cycle, trace, or ELF changes; `./x gate` passes, and `./x memcheck -p sim-engine -p sim-model-cortex-m`,
  since `native.rs` gets [new unsafe calls](#the-unsafe-code).

Per beat, `periph` falls from 2 298 to 1 912, `message-irq` from 2 876 to 2 636, `message-poll` from 4 102 to 3 733
**[M]**. 5b's limit on `membench-registers` waits for this feature: with 5a1 alone the mix would rise by 15.1 %, with
it by 4.6 % **[M]**.

### As built
The author's measurements, the shares against d9c5a44e6:

| | On 4b | After 5a1 | As built |
|---|---:|---:|---:|
| a unit of the test master, limit 950 | 989 | 907 | 941 |
| the contending DMA: one source | 2 621 | 2 020 | 2 008 |
| two, a slot left over at times | 2 366 | 1 827 | 1 812 |
| two, every slot used | 2 309 | 1 786 | 1 771 |
| `sigbench`'s mix | | | -24.1 %, against 4b -35.1 % |
| `irqbench-systick-wfi`, `-preempt` | | | -0.06 %, -0.02 % |

No other window rises, and the generated code of all 69 is unchanged, also with a master listed, where
`membench-registers-status` rises by 1.15 %: the master's target is its register's.

What differs from the text below, and why:
- **The loop's question is a function of its own,** `CortexM::beside`, out of the loop's line, and the wake-ups of a
  sleeping core one more, which saves a running core's turn 8. In the line, a turn with nothing due paid 9 host
  instructions for their registers, and `irqbench-systick-wfi` rose by 0.18 %.
- **`TrackedBus::wake` stays out of the loop's line,** and `Bus::wake_each` and `wakes` in their callers', each by an
  attribute. With the second caller the compiler chose otherwise, at 10 host instructions a turn.
- **A master's leaf answers one register,** `Answered`: the value, the refusal, and whether an input of the core
  changed. `watched_general` gives the pair of [its section](#what-says-that-an-input-changed); passed on as a pair it
  went through memory, about 7 host instructions a transfer.
- **A write tests no count** (the diff read, 2026-12-28). The prototype's test left a write whole until a read had
  made the count's constants, and the general path then ran the same callback. A turn of a guest loop of one store to
  such a register, `STR; B`, with a count of 160 MHz that nothing read: 255 host instructions after 5a1, 276 with the
  test, 189 without; with a count of 48 MHz 300, 321, and 234. Where a read made the constants, 211, 143, and 143; at
  48 MHz 248, 184, and 182. 5b's `BenchCounter`, plain today, becomes watched: the same turn on a plain target costs
  128 at 160 MHz, read or not, so its write pays 15 more where a read has made the constants of the stretch, and 61
  more where none has; at 48 MHz a plain one costs 250, and a watched one less in both.
- **`read_answered`** is `#[inline(always)]` as a guard: the compiler inlines it by itself here. Called, it costs
  `membench-registers-status` 19 %. `write_answered` left to the compiler costs `membench-registers-writes` 49 %.
- **`read_changed`** also ends a store whose delivery was left, so it takes the address in place of the transfer.
- **The record at `General::Whole`** is written anew by the general path or left empty: a watched target without
  connections writes it only where it stored.
- **`Undelivered`'s rustdoc** has its first paragraph split in two, as clippy asks.
- **The tests of no allocation in `sim`** are in the new files `asleep.rs` and `quick.rs`, not in `masters.rs`, whose
  chips have no line into the core and no quick target that delivers.
- **The random tests are shorter than in their first commit,** since a test ran past the watchdog's 300 ms of CPU: the
  programs of `loads.rs` are 40 of 1 000 cycles, a test each, in place of 54 of 3 000 in tests of three; the chips of
  `random_sleeps.rs` are the same 48, a test each, of 1 000 cycles in place of 1 900. The lost interrupt still shows in
  what is left: with `core` taken from an `Ok` answer alone, seeds 6, 13, and 17 fail among others.
- **Two expected values changed** after a failing run, each worked out again by hand from the rule: the sleep's test
  of a changed clock expects 7 wake-ups of the master, not 6, since the seventh, at 687 501 ps, falls into the
  interrupt's entry, which ends at 750 000 ps; and the tests of a delivery that changes the code expect two flushes,
  not one, since the translation of code in RAM lowers the write limit, which flushes once ([the
  lowering](../../architecture/access-site.md#the-write-limits-and-the-lowering)).

## A sleeping core
```text
 run_until ─► wake ─► hand over the lines ─► a wake-up due before `t`? ──no──► run to `t`
      ▲                                        │ yes
      │                                      asleep? ──no──► run to the head
      │                                        │ yes
      │                                        ▼
      │        wake the next instant due ─► did an input of the core change? ──no──► again, up to the bound
      │                                        │ yes: its instant               │ the bound
      └──────────── one run spends the time to there ◄─────────────────────────┘
```
Today each wake-up ends a run also where the core sleeps (`crates/sim-model-cortex-m/src/lib.rs:330-364`). In most of
`dmabench`'s kernels it sleeps while units run. A sleeping core makes no access and changes only by an input or by its
own next event. So the bus wakes one instant after another up to the bound, the earlier of `t` and the core's own
event (`Translate::event`). It stops at the first instant whose delivery changed an input of the core.
- **Exact because** the loop runs the same wake-ups at the same instants in the same order. Then one run spends the
  time to the first edge at or after that instant, as today. The core can't look before the change that wakes it.
- **`Translate::execution` decides,** not a flag of the loop's: the hand-over may have pended an interrupt, or the
  last run `SysTick`'s. It isn't a question alone: for Armv8-M it wakes a sleeping core whose wake-up holds, and puts
  the exception due into the state (`translate/mod.rs:780`). It is now asked twice before one run, by `Core::asleep`
  and by the run's start, with nothing between the two. The second ask must change nothing and answer the same, which
  holds for Armv8-M and which no text requires yet: [the trait says it now](#public-and-crate-api).
- **The run's end** is set to the instant that the bus reached, `t` or an earlier one, as `TrackedBus::wake` sets it
  to the head: so it stays "the instant the engine's budget ends at"
  ([agenda](../../architecture/agenda.md#concepts)). A sleeping core makes no access that would ask it. It costs
  nothing that shows **[M]**.

### What says that an input changed
`Woke::core` (`memory.rs:1684`) decides when the sleep ends, so it must hold for every way in which a wake-up changes
an input of the core. Today it doesn't for one. For a master's transfer, `made` (`master.rs`) takes it from the
answer, and a refused transfer answers `Err`, which carries no change. A write that raises a line and is then refused
would leave the core asleep in one run and wake it in slices, against [the
guarantee](../../architecture/agenda.md#guarantees) that where runs split changes nothing.

`finished`, the end of an access after its callback, which 5a1 took out of `watched_general`, therefore returns the
delivery's `core` beside its answer, whether that is `Ok` or `Err`, and `watched_general`, the leaf of a master's
transfer, passes both on:

```rust
) -> (Result<(T, Option<Change>), BusFault>, bool)
```

The master's leaf passes both on, and the core's leaves drop the second, which their end flag holds already. With the
earlier form the test's core sleeps through the refused write in one run; with this one it stops at the same edge as
in every slicing, by `WFI` and by `WFE` **[M]**. `master::wake` joins `core` from its three sources: the master's own
two functions, the models that wake between two transfers, and each transfer.

**The bound.** 5a1's `Bus::wake_each` and its loop `wakes` have one bound, `through`, and answer nothing, or whether any
wake-up of the call changed an input of the core. They gain `WakeUntil` and answer the instant they reached. At
`WakeUntil::CoreInput` the first instant that changed an input becomes the bound: what else is due at it still wakes,
as in every slicing, and nothing later does. `TrackedBus::wake` and `Bus::wake` pass `WakeUntil::Due`.

**The design read's random chips** say the same: 400 seeds of a model and a master that start each other, two lines,
`SysTick`, changes of the core's clock, `WFI` and `WFE`, PRIMASK, refused transfers, pulses, and several events at one
instant, each in one run and in six slicings. Every access's instant, every cycle count, and every state is equal, and
equal to 4b's: the hash over all accesses is the same on both **[M]**. With `core` taken only from an `Ok` answer it
fails at seed 6. The test is [`rnd.rs`](spikes/eager/read/rnd.rs), the design read's; it is throwaway,
and the shape of the author's own random test.

### When the loop asks
Only where a wake-up is due before `t`: `end < t`, two values it has. The first form of this cut asked after every
run, and `irqbench`, where nothing else wakes, paid for it. The cure needs no change of `Progress` or `CoreState`.
Against 3ed21a613 **[M]**:

| | Window, first form | Window, with the cure | Rust part, first form | Rust part, with the cure |
|---|---:|---:|---:|---:|
| `irqbench-systick-wfi`, 5b's bench machine | +3.67 % | -4.59 % | +4.52 % | -5.65 % |
| the same, today's | +4.48 % | -3.51 % | | |
| `irqbench-systick-preempt`, 5b's | +1.63 % | -1.50 % | +9.53 % | -8.77 % |
| the same, today's | +1.89 % | -1.14 % | +11.1 % | |

- **What the author sees** is the rows of today's bench machine, by the design reads' measurement; with a master
  listed -3.7 and -1.2 %. The fall is 5a1's. Against 5a1 alone this feature raises the two by 0.06 and 0.02 %.
- **An awake core** beside a running master is asked once per wake-up, and once more by the run's start: 31
  instructions. A unit of the test master costs 907 after 5a1, as built, and about 938 here. [Accepted](#decisions):
  to avoid it, `Translate` would need a method more, or `Progress` a field.

## The quick path of a watched target
After 5a1 an access of a target with a model, a master, or a connection has a leaf that seldom delivers, but it
still leaves the helper's own path for `read_general` and the bus's route. Now each watched target that backs no bytes
answers in the function of its route:

```text
 a read of a watched target with no bytes
   the record is emptied ─► a slot may lie before the run's end? ──yes──► the general path makes the access
                              │ no
                            its count one to one with the core's clock? ──no──► the same read in a second function
                              │ yes                                              (its count has constants for this
                            the callback                                          stretch, or the general path)
                              │
                            did it set an output, or a slot before the end? ──no──► the value
                              │ yes
                            the engine's `undelivered`, cold: the delivery, the end, the answer
```
- **The callback runs once.** Where the delivery is left, the quick answer carries the transfer's answer, the value or
  the refusal, in a value that can't be copied ([API](#public-and-crate-api)). `undelivered` hands it to the bus, whose
  `Bus::deliver_quick` delivers and answers by `delivering`, 5a1's end of a watched access that set an output, and so by
  `finished`. The agenda holds no flag for it. The engine's function has a name of its own, since `delivering` is the
  bus's.
- **No arm for an unaligned address.** `undelivered` doesn't align the address again: it passes
  the helper's address and the form's width, which the quick access had aligned. So there is no answer to give for a
  case that can't come. The prototype's first form had one, which would have dropped the delivery in silence.
- **Frames.** `read_answered` and `write_answered` (`native.rs:789`, `:1176`) are `#[inline(always)]`. Called, they
  gave each write of `membench-registers` a frame, 58 % on `writes` **[M]**. And the record is written before the
  tests: written between the test of the count and the count itself, it kept the compiler from seeing that the count's
  slow way is never taken, and each read of `BenchCounter` paid a frame: on 5b's machine 29 instructions more than
  today, and 7 without it **[M]**.
- **The size of the answer.** `Undelivered` holds the value and the refusal, 8 bytes, and no more. With the width in
  it, too, or the whole transfer, the compiler packs the quick answer of every leaf into one word and unpacks it at
  each read: 7 instructions a read of a plain counter, and `sigbench`'s mix at -32.7 in place of -34.8 % **[M]**.

### A count that isn't one to one
`sigbench-periodic` reads a timer that runs on another clock than the core's. The first form refused such a read after
its test, about 19 instructions, and then took the general path. So the kernels `periodic` and `chain` were worse with
the quick path than without it, and the design read took a delivery for the cause. It isn't: these reads set no
output. The forms measured **[M]**, against 4b:

| Form | `periodic` | `chain` | `sigbench`'s mix | `timebase` | `membench-registers`' mix |
|---|---:|---:|---:|---:|---:|
| 5a1, no quick path | -13.9 % | -16.8 % | -14.1 % | | |
| the first form | -8.4 % | -12.0 % | -15.1 % | +25.6 % | +5.7 % |
| one test for both, that the count has constants for this stretch | -39.1 % | -47.0 % | -40.3 % | +23.9 % | +5.7 % |
| one to one in the read's own function, any other ratio in a second one: taken | -32.5 % | -39.4 % | -34.8 % | +6.4 % | +4.6 % |

- **Why the second function is right:** the general path would only call `follow`, which does nothing where the
  count's constants are from this stretch already (`Edges::follow_at`), and then the same callback.
- **Why it is a function of its own:** the callback's count is a call there, and a call gives the function a frame. In
  one function with the first read, `timebase` would pay it. It is `#[inline(never)]`, one per route and form, and
  only for a target that has a count, is watched, and backs no bytes; for every other it folds away.
- **Writes** test no count. No write of a watched target makes a count's constants, on the general path either, so that
  path would run the same callback with the same count. Their callbacks are called, not built in, so they have a frame
  already.

## `READS_CHANGE`
**A master costs loads no exit.** Listing one turned `Bus::READS_CHANGE` on (`memory.rs:2611`, its last clause), and
the generated code of `membench-registers` and `sigbench` grew by up to 4.3 % **[M]**. The clause
`wakes && (woken || consumes)` goes. It stood for loads inside which a model or a master wakes and stores into code.
After [4c](faulted-load.md#the-fix) no such load needs an exit:

| The load, with a wake-up inside | Why no exit is patched |
|---|---|
| it completes | the run ended: a slot is due at an access only where it moved before the run's end, since every transfer of an instruction is at the instruction's first cycle, which lies before the end. `moved` is set then, the change carries the end, and `read_changed` (`native.rs:1033`) and `ended` (`:637`) patch nothing for an access that ended the run. The next run's key check flushes |
| it loads an exception's frame, in the entry or the return block | such an access has no copy, so its end takes effect only at the run's old end ([limits](../../architecture/agenda.md#limits)). But nothing wakes inside it: frames go to RAM, which runs no callback, and only a callback compares the head. Nothing changes for it here |
| it faults | 4c: a faulted access patches nothing, whole or split, and leaves for the engine, whose key check flushes |

- **What stays:** `reads || produces && consumes`, a read callback on a target with bytes, or one that sets an output
  whose reaction stores. Those loads complete in a run that goes on, so they need their exit.
- **4c's completed load that finds the exit 0** isn't reached here: any wake-up inside a load found `moved` set, so
  the run ends. The design read ran 600 random programs in RAM that a master rewrites, in one run and three slicings:
  every observation is 4b's, whose loads had exits, by the same hash over all accesses **[M]**, and 12 of them are
  clean under memcheck. The test is `loads.rs` beside `rnd.rs`, and the shape of the author's own.
- **The premise is `patched-exit`** as 4c built it: only an access that completed and changed code patches an exit.
  This feature adds why a load inside which a model or a master woke never asks for one, though it wrote none: it has
  ended the run. The constant's rustdoc and the entry in `access-site.md` say so. The one load that asks for an exit it
  didn't write stays 4c's: one that delivers an output host code left pending, which finds 0 or an exit of a block the
  arena holds ([limits](../../architecture/access-site.md#limits)). 4c's text and its limit stay.
- **The crash that 4c fixes** is reached by a master's chip in the same way: its form of 4c's cases crashes at
  3ed21a613, and passes here with the clause gone **[M]**, a load nowhere, one refused, and a split one nowhere.

## Public and crate API
**What becomes hidden.** `Bus::read_quick` and `Bus::write_quick` are documented today, and their contract changes.
Today `General` means that nothing was done, and the caller makes the access by `Bus::read` (`memory.rs:2882-2890`).
After this feature a caller that follows that text would make a transfer twice. So the two become `#[doc(hidden)]`, a
crate interface between the bus and the engine, as `deliver_quick` is (the human, 2026-12-26). No crate but
`sim-engine` calls them (`native.rs:899`, `:909`); beside it only `sim`'s own tests do, in `memory.rs`,
`plain_counted.rs`, `tests/unit/pages.rs`, and `tests/unit/masters.rs`, and they pass as they are **[M]**.

```rust
/// What [`Bus::read_quick`] or [`Bus::write_quick`] left of an access that it didn't finish. A crate interface, as
/// they are.
///
/// ```
/// assert_eq!(sim::memory::General::default().to_string(), "the access takes the general path");
/// ```
#[derive(Debug, Default, PartialEq, Eq, thiserror::Error)]
pub enum General {
    /// All of it: no transfer was made, and the caller makes the access by [`Bus::read`] or [`Bus::write`]. So
    /// answers, by constants of the chip,
    /// - a watched target, one with a model, a master, or a connection from it or to it on a chip whose accesses may
    ///   end a run ([`Bus::ENDS_RUNS`]): always where it backs bytes, and where it backs none, while a slot may lie
    ///   before the run's end;
    /// - a target with a connection from it on any other chip: always;
    /// - a target with a listed count ([`Chip::COUNTS`]) that isn't one to one with the core's clock, but for a write
    ///   of a watched one, which doesn't depend on the count.
    #[default]
    #[error("the access takes the general path")]
    Whole,
    /// Its delivery and its end: the transfer is made, and its callback set an output or a slot before the run's end.
    /// The caller goes on by [`Bus::deliver_quick`], and doesn't make the access again.
    #[error("the access's delivery is left")]
    Delivery(Undelivered),
}

/// The answer of a transfer that is made and whose delivery is left ([`General::Delivery`]): the value read, 0 for a
/// write, or the refusal. Neither `Clone` nor `Copy`, and only the bus makes one, so that each is delivered at most
/// once. One register of a helper's arguments. A crate interface.
#[derive(Debug, PartialEq, Eq)]
#[repr(C)]
#[must_use = "Bus::deliver_quick delivers what the access changed"]
pub struct Undelivered { /* the value, and whether it was refused */ }

const _: () = assert!(size_of::<Undelivered>() == 8);
```

`General` loses `Clone` and `Copy`. `General::default()` stays, so its test in `plain_counted.rs` and its own example
do, too. The new text of the two functions, whose examples follow it as today, and of the constant:

```rust
impl<C: Chip> Bus<C> {
    /// The read that an engine's helper makes before [`Bus::read`]: finished here, in the caller's line,
    /// where nothing is left to do after the target's callback. A crate interface.
    ///
    /// Where something is left, it answers [`General`], and what the caller does next depends on it: at
    /// [`General::Whole`] no transfer was made, and it makes the access by [`Bus::read`]; at [`General::Delivery`]
    /// the transfer is made, its callback ran, and the caller goes on by [`Bus::deliver_quick`]. A second
    /// [`Bus::read`] there would make the transfer twice. Both ways lie out of the helper's line, so that it keeps no
    /// frame for them (specs/architecture/route.md, "The frameless helper").
    ///
    /// # Errors
    /// [`General`], as above; inside `Ok`, [`Bus::read`]'s.
    #[doc(hidden)]
    pub fn read_quick(/* as today */);

    /// The write that an engine's helper makes before [`Bus::write`], as [`Bus::read_quick`]: at [`General::Whole`]
    /// the caller makes the access by [`Bus::write`], and at [`General::Delivery`], where the transfer is made, it
    /// goes on by [`Bus::deliver_quick`]. A crate interface.
    ///
    /// # Errors
    /// As [`Bus::read_quick`]'s.
    #[doc(hidden)]
    pub fn write_quick(/* as today */);

    /// Whether a read may change bytes a fetch reads in a run that goes on after it: a target of `C` that backs bytes
    /// has a range with a read callback, or a connection's producer has a target with a read callback and a
    /// connection's consumer a target that backs bytes. A fetch reads only a target's bytes, and a callback of a
    /// target that backs none stores none. A read inside which a model or a master wakes may change such bytes too,
    /// but it ends the run ([`Change::ends_run`]), and the next one's check of the code finds the change; so it
    /// doesn't count here, and a chip pays nothing in its loads for a master.
    pub const READS_CHANGE: bool;
}
```

**Crate interfaces of `sim`:**

```rust
/// Where the wake-ups of [`Bus::wake_each`] end. A crate interface.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeUntil {
    /// After every one due.
    Due,
    /// Also after the first instant that changed an input of the core: a sleeping core's.
    CoreInput,
}

impl<C: Chip> Bus<C> {
    /// [`Bus::wake`] up to where `until` ends it: the stores of each transfer and of each instant's models go to
    /// `stored`, each their own range, and the record is left empty. The instant it reached: `through`, or an earlier
    /// one that changed an input of the core. A crate interface.
    #[doc(hidden)]
    pub fn wake_each(&mut self, through: Instant, until: WakeUntil, stored: impl FnMut(Range<u64>)) -> Instant;

    /// The rest of a quick access of `width` at `addr` that answered [`General::Delivery`], which made the transfer:
    /// the delivery along its target's connections and the end of the run, at the instant `at` of the access, and the
    /// access's answer, a write's value 0. A crate interface.
    ///
    /// # Errors
    /// The [`BusFault`] with which the access's callback refused it; its changes are delivered all the same.
    #[doc(hidden)]
    pub fn deliver_quick<'m, M: Into<AccessInstant<'m>>>(
        &mut self,
        (addr, width, answer): (u32, Width, Undelivered),
        at: impl Fn() -> M,
    ) -> Result<(u32, Option<Change>), BusFault>;

    /// Whether the target `I` answers a read by a second function where its listed count isn't one to one with the
    /// core's clock: `BY_CALL` of [`Bus::read_quick_at`]. A crate interface.
    #[doc(hidden)]
    pub const fn reads_by_call<const I: usize>() -> bool;
    #[doc(hidden)]
    pub fn read_quick_at<'m, const I: usize, const BY_CALL: bool, M: Into<AccessInstant<'m>>>(/* as today */);
}
```

**Of `sim-engine`,** for a core's loop:

```rust
/// How a core sleeps ([`Core::asleep`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asleep {
    /// The cycles from now to its own next event, such as the wrap of its timer; `None` where only an input wakes it.
    pub event: Option<CycleCount>,
}

impl<I: Translate> Core<I> {
    /// How the core sleeps; `None` where it doesn't. It asks the architecture as a run's start does
    /// ([`Translate::execution`]), so a sleeping core whose wake-up holds is awake after it, and the run asks again.
    pub fn asleep(&mut self) -> Option<Asleep>;
}

impl<C: Chip> TrackedBus<C> {
    /// [`TrackedBus::wake`] for a core that sleeps: wakes the models and the masters due at or before `through`, up
    /// to the first instant that changed an input of the core, and sets the run's end to the instant it reached, that
    /// one or `through`, which it returns. A crate interface.
    pub fn wake_asleep(&mut self, through: Instant) -> Instant;
}
```

**The contract of `Translate::execution`** (`crates/sim/src/exec/block.rs:231`), a public trait's, gains a caller and
a promise. Its text becomes:

```rust
/// What the core does by its state, at a run's start, after each exit that changed the state, and where a core's loop
/// asks whether it sleeps. Before it answers, the architecture may write into its state what the core takes next.
/// Asked again with nothing in between, it answers the same and changes nothing.
fn execution(&mut self) -> Execution<Self::Stop>;
```

`Progress` and `CoreState` don't change. Every name and signature here is built **[M]**.

## The unsafe code
`sim-engine`'s `native.rs` gets five unsafe calls. Each relies on `entered`'s contract (`native.rs`,
`space-is-the-bus`): the context and what its `space` reaches are referred to by nothing else during the call.

| Site | Why it is sound |
|---|---|
| `undelivered`, its `entered` | it is reached by a tail call alone, with the helper's own `entry`, and makes its references anew. `read_answered` holds none at the call; `write_answered` holds its parameter `&Space`, which `entered`'s contract allows, since it protects the caller's two pointers and not what they point to. So does today's call of `write_general` from there |
| `undelivered`, its call of `refused` | in the arm of a refusal: `context`, `space`, and the borrow `shared` in the closure of the instant have had their last use in `deliver_quick`, and `refused` makes its own from `entry` |
| `read_answered`, the call through `whole` | the pointer is one of two functions of the helper's signature and contract, `read_general` or `read_by_call`, picked by a constant. It holds no reference there, as today at the direct call |
| `read_by_call`, its call of `read_at` | it passes its own arguments on and makes no reference |
| the two tail calls to `undelivered` | the caller's contract is the callee's, `entered`'s |

**The instant,** on which no memory depends: a load's is the context's `before`, which `read` stored before the route
and which nothing writes until the load is done. A store's is its budget and word, which are arguments still, since a
store doesn't write `before`. It is what `refused` does today. A wrong one is a wrong instant for the delivery.
Memcheck of the tests of `sim-engine` and `sim-model-cortex-m` is clean on the prototype, 1 191 of 1 191 **[M]**.

## Invariants
**`rare-from-scratch`** ([route.md](../../architecture/route.md#invariants-not-enforced-by-types), `:153`) says that
every `General` answer made no transfer, so that the cold function makes the access once. `General::Delivery` has made
it. The new form, in place of the sentence on `General`:

> Its path to the jump is `I::align`, `entered`, the route, and the quick access. Where that answers
> `General::Whole`, it made no transfer and changed nothing but the bus's record, which the general path writes anew;
> the cold function, total over every alignment, redoes the access from the same arguments and makes it once. Where it
> answers `General::Delivery`, the transfer is made, and the tail call is to `undelivered`, which makes none: it hands
> the answer to `Bus::deliver_quick` with the helper's address and its form's width, which are the transfer's.

Its sites gain `read_by_call`, which makes the access anew as the cold function does, and `undelivered`. Its assumption
on `Translate::align` reaches no further: `undelivered` doesn't call it.

The part that a type now carries: `Undelivered` can't be copied or made outside the bus, so an answer is delivered at
most once. What none carries: that `undelivered` passes the address and the width of that transfer. Exit: a register
read twice, or a delivery along another target's connections; never memory. Tests: a target that counts its transfers,
on a read, a write, and each refused, in each width, where the callback sets an output, moves a slot, both, and
neither; each makes one transfer and one delivery, at the access's instant.

**`patched-exit`:** [above](#reads_change).

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| `Core::asleep`, `TrackedBus::wake_asleep`, `WakeUntil` | a run per wake-up of a sleeping core; the one bound of 5a1's `Bus::wake_each` |
| the quick path of a watched target; `General::Delivery`, `Undelivered`, `undelivered` | `General` as the one answer of every watched target |
| the second function of a read, `read_by_call` | the general path for a count of another ratio |
| nothing | the clause for loads in `READS_CHANGE` |

The prototype picks a model's wake-up by a `match` of sixteen arms with an `unreachable!` past them. It stays out: 5a1's
tables by slot (`WakeModels`, `WakeMasters`) have a row for each.

## Tests of others that change
- **Approved by the human, 2026-12-26:** `crates/sim/tests/unit/masters.rs:784`, `:779` at d9c5a44e6, whose first row
  expects `READS_CHANGE` true: `[true, true, false]` in place of `[true; 3]`.
- **Approved by the human after the design read, 2026-12-27:**
  - `crates/sim/tests/unit/wakes.rs`: 5a1's three calls of `Bus::wake_each` pass `WakeUntil::Due`, with its import;
    every expected value and assertion stays. Why: the function's agreed signature gains the bound, and without it the
    file doesn't compile.
  - `crates/sim/tests/unit/masters.rs`: the test of the row above is named
    `a_master_alone_ends_runs_and_no_read_changes_bytes_in_one_that_goes_on`, and its doc comment says so; no other
    check changes. Why: both said that a master's reads change bytes a fetch reads, which the row no longer states.
- **The two examples** of `Bus::read_quick` and `Bus::write_quick` stay as doctests of the hidden functions, which run
  as any. Each shows that a target with a model takes the general path, by one that backs no byte, which now answers
  there. In each, `BACKED` of its `Alarm` becomes 4 in place of 0; every assertion stays, and both pass **[M]**.

With these, the unit and documentation tests of `sim`, `sim-engine`, `sim-arch-armv8m`, `sim-model-cortex-m`, and
`sim-model-bench` pass on the prototype, 6 304 of 6 304 **[M]**.

## Mutation skips
| Skip | What becomes of it |
|---|---|
| `memory.rs:1917` at d9c5a44e6, on `core` in `wake_instant`, "`moved` already ends the run" | goes: the reason held only for an access. The test of a line that a model raises beside a sleeping core kills it |
| `:1790` at d9c5a44e6, on the loop's `any` | stays: only an access reads it, and the loop's stop reads each instant's own |
| new: `end < t` always true | a shortcut: with no wake-up due the bus wakes none, and one run spends the time |
| none for the quick path's test of `moved` and of the count | the tests of `quick.rs` see which path answered |
| `code.rs:156-158` | stay, with 4c's reason |

## Risks
- **The quick path's frame.** The helpers get a third and a fourth way out. Where the compiler keeps a frame for one,
  all register accesses pay. `status`, `writes`, and `config` show it at once; they didn't move **[M]**. The author
  reads the listing of a counter's read for a push before the route.
- **A core asleep on an input that only its state knows,** such as an event from another core: the shortcut holds for
  one core per chip, as the agenda's loop does ([limits](../../architecture/agenda.md#limits)).
- **A new way to change an input of the core** that forgets `core` would sleep through it. There is one place that
  says so, `commit_wave`, and every way passes it on by value.
- **`message-poll`'s gain** depends on how often firmware polls registers that back no bytes.

## Docs that change
`agenda.md` ("The run loop" with the core asleep, "The check on the callback path"), `access-site.md`
(`patched-exit`'s reason), `memory.md` ("Code tracking"), `route.md` ("The frameless helper", `rare-from-scratch`),
`interrupts.md` (waking; "Ask", `:41`, gains the loop's: "at a run's start, after each exit that changed the state,
and where the core's loop asks whether it sleeps, which changes nothing for the run's own ask"),
`coding-guidelines.md` ("Runtime hygiene", [the hot paths](#tests-that-decide-done)), and the rustdoc
[above](#public-and-crate-api).

**`exceptions.md:264`,** a decision whose reason ends, "the caller needs it for nothing", becomes:

> No `Sleeping` in `CoreState`: a sleeping core spends its budget, and the caller runs it again. A loop that needs to
> know, so that it can wake the chip's models and masters without a run each, asks `Core::asleep` before the run. Why:
> what a run's end knows is stale by then, since the hand-over of the lines may wake the core; and a loop asks only
> where a wake-up is due, so a machine where none is pays nothing (`irqbench` doesn't rise).

## Steps
1. `READS_CHANGE`, with the master's cases.
2. The sleeping core: `core` beside the answer, then the loop, with their tests; `irqbench`.
3. The quick path, then its second function; `./x bench` after each, the listing of a counter's read; memcheck.

## Tests that decide "done"
- **The sleeping core,** by `WFI` and `WFE`, each in one run and in slices of 6 250, 7 000, and 33 333 ps. A line
  raised by each of these ends the sleep at its edge: a transfer's callback; one of a write and of a read that are
  then refused; the master's `wake`; its `answer`; a model that a transfer's reaction arms at its instant, so that it
  wakes between two of the master's transfers; a model at its own instant. All seven stop at the same cycle in the
  prototype **[M]** ([the patch](spikes/eager/asleep-test.patch), which has the next three, too).
- **A mask:** PRIMASK holds the interrupt back and `WFI` ends all the same, so the core runs on after it; under a
  BASEPRI that masks it the line rises, the core stays asleep, and the master goes on. Equal at every slicing **[M]**.
- **A halt:** only an instruction halts a core, a `BKPT`, so none halts while it sleeps. The nearest case: each sleep
  ends in a handler that halts, the chip stands still while the core is halted, and resumed it returns and sleeps
  again. Five such halts lie at the same cycles in every slicing **[M]**.
- **Also:** a wrap of `SysTick` between two wake-ups, a change of the core's clock while it sleeps, and a host's
  `run_until` that ends between two wake-ups. The random test covers all three; each gets a case worked out by hand.
- **The count of rounds** needs no new seam, and no `Cell`, which model code doesn't have: the loop asks the chip for
  its lines once a round, through `CortexMChip::LINES`, a function that the test's chip gives and that gets `&mut
  State`. It counts its calls there. The deliveries of a line call it, too, and the test of an output of the master's
  own target after each of its calls; so the test's line comes from another target, and the master's has no
  connection. A sleep of 2 000 cycles and one of 200 000 beside the master take 5 rounds each **[M]**. `Stats` can't
  show it, since a sleeping core's run enters no generated code.
- **No allocation,** in tests beside those that exist, which stay as they are: the wake-ups beside a sleep, and the
  delivery after a quick store, the handler's that lowers the line, in `sim-model-cortex-m`
  (`a_sleep_beside_a_master_and_a_quick_delivery_allocate_nothing`, passes **[M]**); and `Bus::wake_each` up to an
  input of the core, and `Bus::deliver_quick`, in `sim`'s `masters.rs`. "Runtime hygiene" names both paths: "a
  sleeping core's wake-ups without a run" and "the delivery after a quick access".
- **Random programs,** of the shape of the design read's `rnd.rs` and `loads.rs`: one run against slicings.
- **The transfer made once,** as [above](#invariants).
- **The loads:** 4b's `a_master_that_wakes_inside_a_load_changes_the_next_instruction`, its twin whose load is
  refused, one that is split, and 4c's cases on a chip whose one slot is a master's.
- **The second function:** a count at another ratio, and one with no ratio at all, read by the quick path and by the
  general one at the same instants, equal.

## Decisions
The human's, 2026-12-26.
- 5a2 is a part of its own, after 5a1. Why: it touches the engine's `unsafe` code and the run loop.
- The crash of a faulted load is fixed in this milestone, before this feature, as [4c](faulted-load.md). Why: the
  bench DMA stores into RAM that can hold code.
- `irqbench`'s rise is reported with and without the cure, and then decided; no limit is set. The numbers are
  [above](#when-the-loop-asks): with the cure there is no rise.
- The row of `masters.rs` changes. Why: it states the constant that this feature corrects.
- `Bus::read_quick` and `Bus::write_quick` become hidden. Why: their contract changes, a caller that follows today's
  text would make a transfer twice, and only the engine calls them.
- An awake core pays 31 instructions per wake-up for the second ask, about 938 against 907 a unit. Why: a method more on
  `Translate`, or a field more in `Progress`, for 3 % of a unit isn't worth its text.
- The limit for a unit of the test master is 950, in place of 940 (2026-12-27). Why: 5a1 came out at 907, not at the
  prototype's 893.
- The design read's fourteen findings are accepted.
