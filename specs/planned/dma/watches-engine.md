# Feature 6b: watches in the engine

Status: design note; its design read's nine findings in, decided by the human (2026-12-30); built after 6a. Milestone:
[dma](README.md). Builds on [feature 6a](watches.md), which holds what both share: the watches, the refusals, the
catch-ups, the turn, and what a lazy master must keep to. Concept: [watches](concept.md#watches). Every `file:line` is
at b2adda3a7; `block.rs` is `crates/sim/src/exec/block.rs`, `memory.rs` is `crates/sim-arch-armv8m/src/translate/`'s,
and `lib.rs`, `code.rs`, `map.rs`, `routine.rs`, and `native.rs` are `crates/sim-engine/src/`'s. **[M]** marks what the
prototype measured or ran ([its results](spikes/watches/results.txt), rounds 8 and 9), **[E]** an estimate, **[U]** what
nobody verified. Costs are host instructions in `./x bench`'s windows, but where they are cycles; the prototype stands
on f0624321d.

## Goal
The core's accesses meet the watches: a load, a store, a fetch, and an exception's frame. So firmware sees a lazy
transfer's bytes as an eager one's. Done when:
- on a test chip with a lazy master, every observation equals the same chip's with the transfer eager, whole and at
  every slicing, but for the two [limits](#limits) that a test pins: a run whose exception frame starts the transfer,
  and two cores in turns of several cycles. Shown by the enumeration's cells for the core, and by seeded programs with
  accesses in, beside, and across the watched ranges, with halts in the middle, and with code in them;
- the bounds below hold, and the author's report gives the margin of each on the final code;
- no stored cycle, trace, or ELF changes, `./x gate` passes, and so does `./x memcheck -p sim-engine`, since `native.rs`
  gets new `unsafe` calls.

**The bounds,** decided by the human (2026-12-29), hold for 6a and 6b together, against the tree without either:

| | A chip with no lazy master: the bench machine as it is | A chip that lists one that starts nothing: a patch that isn't committed |
|---|---|---|
| the generated code of the benchmarks | unchanged (**[M]** 84 of 84 the same) | the site's compare reads the context |
| CoreMark and Embench's 19 | up to 0.5 % (**[M]** +0.36 %, 0.01 %) | up to 0.7 % (**[M]** +0.55 %, 0.01 %) |
| `dmabench`'s ten kernels and its mix, `BenchDma` eager | up to 0.5 % (**[M]** +0.28 %, `ring-in`) | up to 0.9 % (**[M]** +0.41 %, `head`; the mix -0.15 %) |
| `irqbench`'s windows | up to 0.5 % (**[M]** +0.05 %) | up to 1.5 % (**[M]** +1.14 %, `svc-number`) |
| `membench-code`, whose stores all take the helper | up to 0.5 % (**[M]** +0.23 %) | up to 3 % (**[M]** +2.44 %, `calls`) |
| every other window | up to 0.6 % (**[M]** +0.41 %, `membench-system-packets`) | up to 0.7 % (**[M]** +0.60 %, the same) |
| host cycles: CoreMark | within ±1 % (**[M]** +0.1 %) | up to 5 % (**[M]** +3.9 %) |
| host cycles: the median of Embench's 19 | within ±1 % (**[M]** -0.1 %) | up to 4 % (**[M]** +3.4 %) |
| host cycles: the median of `dmabench`'s ten kernels, every row above 5 % named in the author's report | within 2 % (**[M]** +0.8 %) | up to 3 % (**[M]** +1.2 %) |

**How host cycles are judged:** by `cycles.py`, 11 interleaved rounds, with nothing else running on the machine. Every
round runs the base tree twice, and the difference of its two runs is the noise. A group counts where its median noise
is at most 1 %; else it is measured again. **`irqbench`, `membench-registers`, `membench-system`, and `sigbench` have no
bound in host cycles:** here their noise was 1.1 to 1.8 %, above what counts, and their instructions are bounded.

| Host cycles, the median of the group **[M]** | None listed | One listed that starts nothing | The worst | Noise |
|---|---:|---:|---|---:|
| CoreMark | +0.1 % | +3.9 % | | 0.8 % |
| Embench, 19 | -0.1 % | +3.4 % | `edn` +9.9, `matmult-int` +9.1, `statemate` +8.8, `crc32` +6.1, `qrduino` +5.1 % | 0.7 % |
| `membench-arrays`, 8 | -0.1 % | +3.1 % | `bignum` +8.1 % | 0.7 % |
| `membench-code`, 8 | +0.2 % | +3.5 % | `copies` +5.4 % | 0.4 % |
| `dmabench`, 10, eager | +0.8 % | +1.2 % | `message-poll` +4.8, `2d-irq` +4.6 % | 0.9 % |

- **They are older than the instructions:** measured before the last changes of the prototype, a faulted fetch, the
  question of `fetch_meets`, and `made` below. Those change no code of the site; nobody measured the cycles again
  **[U]**.
- **A row moves by its code's place in memory,** too: with one listed `embench-nsichneu` takes 18 to 19 % fewer cycles,
  in three runs; with none `dmabench-periph` takes 3 % more. Why is **[U]**.
- **What the check costs the milestone's speed target,** plainly: an eager DMA on a chip with a lazy master takes at
  most 0.41 % more host instructions, 1.2 % more host cycles in the median of the ten kernels, 4.8 % in the worst
  (`message-poll`), and 1.8 % in the mix **[M]**. The programs without a DMA pay more, since they make more plain
  accesses.

**An eager unit's cost hangs on the shape of `made`** (`crates/sim/src/memory/master.rs:284`), which is 6a's. The
prototype first gave it two parameters of the compiler's, whether the chip has a lazy master and whose slot it runs for,
and the catch-up in it. Then a unit cost 6 instructions more also with no lazy master listed, inside `wake_master`; and
after a change of `BlockOut::limit_at` alone, 16 to 18 more, `2d-poll` +1.60 % with one listed, past its bound **[M]**.
With `made` as it is today and the catch-up in its caller the rise is gone in both, and the table's numbers are of that
shape **[M]**. So 6a builds it so.

**With no lazy master listed the rises left are the translator's own work,** not the guest's: its code moved. The
windows of `./x bench` are short, so CoreMark's 63 000 instructions show as 0.36 %; over the whole program it is 0.00 %
**[M]**.

Out: what 6a holds; `BenchDma`'s lazy form, which is feature 7's.

## The design in short
**The core checks at every access already: the site compares the address with a limit. On a chip with a lazy master the
limit is read from the context, and while a watch stands it is 0.** Then every plain access misses, takes the cold path
it has today, and reaches the helper it has today, which tests the watches.

```text
 a master's wake-up sets or releases a watch
        │ the next run starts: Translator::run asks the bus, and writes the context's limits: 0, or as they are
        ▼
 site:  lea ecx, [rax - base] ; cmp ecx, [context limit] ; jae cold       every access, one compare as today
        │ below it: inline                     │ no watch: another memory, a register   │ a watch: always
        ▼                                      ▼                                        ▼
      done                              memories 1 to 7, the routines, the helper  ◄────┘ all miss, up to the helper
                                                                               │ may the address meet a watch?
                                                                    no: as today    yes: Bus::meet, then the access
```

- **One version of the code,** the one that runs today: no slow version, no bias, no second table of helpers.
- **The human took it for its simplicity** and accepts its cost on every access of a chip with a lazy master
  ([decisions](#decisions)). The slow version costs the blocks nothing; it was measured and not taken.
- **A chip without a lazy master** keeps its immediates and pays nothing at an access.

## How it works
### The site
- **On a chip with a lazy master both limits of a memory lie in the context,** the read's and the write's, for each of
  the up to 8 memories and each width: 48 words of 4 bytes. A read's is its memory's length less the access's bytes plus
  1, a write's is its write limit. So both compare the same way.
- **The encoding is `cmp ecx, dword [rsp + at] ; jae cold`,** in place of `cmp ecx, imm ; ja` or `jae`
  (`Emitter::access_memory`, `memory.rs:208`). One instruction, as today, and no register. The other two were measured
  in [round 2](spikes/watches/forms.md): the limit loaded into a register first cost up to 7 % more instructions for as
  many cycles; a test of the memory's host address, made negative by a watch, 1 to 10 % more instructions, and CoreMark
  3.5 % more cycles **[M]**.
- **The value under a watch is 0,** for every memory, direction, and width: no offset is below 0, so no access is served
  inline. A read of an input goes through the helper, too, where nothing meets it. A second value that lets it through
  would be a second state of the context; no measurement asks for it.
- **No host address is touched.** Round 2's prototype of this form crashed once: a watch on an input left reads inline
  while it had made the memory's host address negative. Its fix was one word for both directions. Here the word is the
  limit alone, so the case can't arise.
- **One emitter, one question:** `BlockOut::limit_at(k, direction, width)` answers the word's displacement on such a
  chip, and `None` on every other, where the immediate is written as today. Memory 0's inline test and the cold path's
  memories 1 to 7 are the same function, so both follow.
- **The small ranges' routines** keep their immediates. A site calls them through a context word already (`call [rsp +
  at]`). While a watch stands the six words name one routine that serves nothing, `clc ; ret`, so the access goes on to
  the helper. No site's code changes for it.
- **An exception's frame** is taken inline by one compare for its 8 words (`Emitter::frame_memory`, `memory.rs:165`; the
  entry's at `exception.rs:276`, the return's at `:546`). **Its bound stays an immediate,** also on such a chip: the
  memory's length or its write limit, less the frame's bytes. In front of it stand two instructions, `cmp dword [rsp +
  at], 0 ; je slow`, on the memory's word limit, which only ask whether a watch stands. Its slow way is today's.

### When the limits are written
**In one place: `Translator::run` (`lib.rs:537`), before the run.** That is early enough for every access, but after
[one case](#limits): an exception's frame in a target's window, which starts a transfer without ending the run. Where
`Bus::is_watched` differs from what the context says, `Context::watch` writes the limits and the six routines' words:
all 0 and the routine that serves nothing, or the values kept beside them. Each path of a set or a release leads there:

| Where the watch is set or released | Why the next access that matters sees it |
|---|---|
| in a wake-up between two runs | the next run starts by it |
| in a wake-up inside an access, such as a store that starts a transfer | the access set the master's slot at its own instant, so the run ends after its instruction ([a start](masters.md#a-start-at-the-writes-instant)). What the instruction still accesses is at the same instant, at which no unit is due ([set-after-the-due](watches.md#invariants)) |
| in a wake-up while the core sleeps | the core runs no code until its next run |
| on a bus with two cores | each translator has its own context, which follows the bus at its own run's start |
| a release that the run in progress doesn't see | the limits stay 0: slower, never wrong |

- **A chain goes on.** The run after a set enters the same blocks and leaves none for the watch: their accesses read
  another word. Nothing is flushed, patched, or translated.
- **Writing it inside the helper, too,** before it returns to the code, was tried. Without it no cell of the core and
  none of 1 500 random programs changed **[M]**. So it is left out.

### The write limit's lowering
**It stays as it is on every chip, its flush too:** a translation below a limit lowers it, with a fresh key and a
counted flush (`Engine::relimit`, `lib.rs:708`). On a chip with a lazy master the key's check then writes the lowered
limits into the context, beside patching the routines. **There a write limit has two carriers:** the context's word,
which each store reads, and the immediate in an exception's frame, which each block with a frame holds. The routines
hold theirs as immediates, as today. So the flush is needed: without it a frame would be stored inline into code that
was translated since. And another translator of the bus learns of a lowering by the key alone.

### The helper
- **The test is in the function of the address's route** (`read_at`, `native.rs:759`; `write_at`, `:1245`), before the
  bus's quick path: `Bus::may_meet::<T>(address)`, the target `T` a constant.

| The target | Its test |
|---|---|
| may hold a transfer's bytes: one of 6a's `SOURCE` | does a watch stand (one byte); then, is the address in the watches' hull, which 6a keeps |
| is a lazy master's | does a watch stand |
| any other, such as a timer | none: the compiler leaves it out |
| a page that two targets share | does a watch stand |

- **Where it may meet one,** the function leaves by a tail call to the general one with its own arguments
  (`read_general`, `:1084`; `write_general`, `:1333`), as an unaligned access does today. There `Bus::meet` finds the
  masters whose ranges the access meets, by range, direction, and the master's own target, catches each up through the
  access's instant, and the access goes on through the bus. The quick path and its leaves don't change.
- **A call in place of the tail call was tried.** It gave each store through the helper a frame: `membench-code` +15 %
  with nothing watched, against +2.2 % **[M]**.
- **Unaligned and split accesses** test each transfer in the core's read and write (`code.rs:286`, `:268`).
- **An `STM` over its own later words:** a store that starts a transfer and goes on into its source or its output does
  so at one instant. No unit is due before the next one, so each word lands as with an eager transfer.
- **A hit** costs a catch-up beside the helper; a poll of a lazy master's register where nothing is due costs 184
  instructions more than with the transfer eager ([what a poll costs](watches.md#what-a-poll-costs)).

### Fetches and the code tracking
A catch-up before a fetch from a watched output isn't enough: the translator reads a block ahead of its instant, and a
later unit changes the code while it runs without any access. So **a fetch from a watched output makes the chip's lazy
transfers eager**:
1. `Fetching::fetch` (`code.rs:308`) finds that the bytes lie in a watched output, and notes it in the code tracking. It
   asks only where the chip has a lazy master, a field of the tracking set at its making: elsewhere a fetch makes no
   call more.
2. The run ends before the block runs, at the boundary where the core stands: the engine asks where it compiled one, and
   leaves the run no time (`run_with`, `lib.rs:872`). A run that compiles nothing asks nothing. **A fetch that faults
   after one that met an output ends the run, too, and raises nothing:** the bytes before it may be stale, and what
   looks like the first half of a 32-bit instruction makes the translator fetch a halfword that the program never
   reaches, past the end of a RAM. Each place that takes a fetch's fault does so: `run_with`, `patch_to` (`:790`),
   `resume` (`:1078`), and `fill` (`:1125`). In `resume` only a watch that the same instruction set can stand, at whose
   instant no unit is due: the next run fetches the same bytes at the same pc, faults before it repeats an access, and
   raises it, by reading.
3. `TrackedBus::wake` (`lib.rs:243`) wakes what is due, then `Bus::make_eager` catches up, drops the watches, and calls
   `Lazy::eager`, where the master sets the slot of its next unit; the code gets a fresh key. It does so on a path of
   its own, taken where a watch stood in the wake-ups.
4. The next run fetches again, and translates the block from the bytes of its instant; a fetch that faults now is the
   program's own. From there on each unit is a master's store, which the tracking tests as it does today, by the stores
   of each wake-up.

**So a catch-up never changes translated code:** what the output held was discarded at the set, and what is fetched from
it later runs only once no watch stands. A catch-up's stores need no test against the code's ranges, and a load needs no
exit. `Bus::READS_CHANGE` stays as [5a2 leaves it](eager-engine.md#reads_change), also on a chip with a lazy master.

### Host code after a run
`CortexM::run_until` (`crates/sim-model-cortex-m/src/lib.rs:333`) catches up through the core's now before both of its
returns after the wake-ups, the deadline's (`:348`) and a stop's (`:345`), which [5d](stop-wakes.md) sends through them.
So host code sees every unit due at the core's now; after a stop that is the stop's instant, which may lie before or
after the instant returned.
- **A call on a core that has stopped already** (`:334`) wakes nothing and catches nothing up
  ([5d](stop-wakes.md#limits)). Host code that then reads a lazy transfer's buffer sees the units due at the stop's
  instant and no more, however late the instant it asked for: as with an eager transfer, which stands still with the
  chip. The next units come with the first run after the resume.

### Under a watch
The same lazy transfers with the core's side left out, so that it skips the watches, against the whole **[M]**: `copy`
+3.2 %, `2d-irq` +17.1 %, `2d-poll` 0.0 %, the seven other kernels at most +0.01 %. `2d-irq`'s handler and its main loop
work on plain bytes while the unit runs, all through the helper. Against eager transfers, with `BenchDma`'s lazy
stand-in:

| `dmabench` | Lazy against eager **[M]** |
|---|---:|
| `copy` | -99.1 % |
| `2d-irq` | -75.9 % |
| `2d-poll` | -64.6 % |
| `ring-out`, `message-poll`, `list`, `ring-in`, `message-irq` | +0.3 to +2.3 % |
| `periph`, `head` | +3.7, +7.5 % |

The rises are the stand-in's own search for conflicts at each start, outside this feature's bounds. **Feature 7 owns the
targets for the lazy kernels.**

## Interfaces
**The architecture-facing interface of `sim`,** approved by the human (2026-12-29), word for word:

```rust
pub struct Layout {
    // ... as today, and:
    /// The offset from the context's base of the limits that the code compares with, on a chip with a lazy master
    /// ([`Bus::LAZY`](crate::memory::Bus::LAZY)): for each memory of [`Layout::map`], for reads and then for writes,
    /// for each width, a `u32`. `None` on every other chip, whose limits are immediates of the code.
    pub limits: Option<i32>,
}

impl BlockOut {
    /// The displacement from the stack pointer of the limit of memory `k` of the map for an access of `width` in
    /// `direction`: the `u32` that its offset into the memory must lie below to be taken inline, 0 while a watch
    /// stands. `None` on a chip whose limits are immediates: a read's is the memory's end, a write's
    /// [`BlockOut::write_limit`].
    pub fn limit_at(&self, k: usize, direction: Direction, width: Width) -> Option<i32>;
}
```

`Direction` is `sim`'s own (`block.rs:720`). `BlockOut::map`, `routines`, `write_limit`, and `begin_stepping` stay word
for word, but for [their texts](#texts-that-become-false).

**The crates' own,** `#[doc(hidden)]`. 6a provides, beside [its list](watches.md#interfaces), since its own conflicts
use them: `Lazy::eager`, which turns a master's transfers eager, `Bus::make_eager`, which calls it, and the watches'
hull, which holds every range that stands, its end in `u64`, since a range may end at 2^32:

```rust
pub struct Lazy<S> {
    // ... the master and the mover, and:
    /// The master's lazy transfers are caught up and their watches gone: it goes on eagerly, and sets its slot, through
    /// the view, after the instant.
    pub eager: fn(&mut S, &mut View<'_>, Instant),
}

impl<C: Chip> Bus<C> {
    /// The catch-up through `at`, after which every lazy transfer goes on eagerly ([`Lazy::eager`]).
    pub fn make_eager(&mut self, at: Instant);
}
```

This feature adds:

```rust
impl<C: Chip> Bus<C> {
    /// Whether an access of the target `I` at `addr`, aligned or not, may meet a watch: a constant `false` for a target
    /// that can hold none and isn't a lazy master's.
    pub const fn may_meet<const I: usize>(&self, addr: u32) -> bool;
    /// [`Bus::wake_each`], and whether a watch stood in it.
    pub fn wake_watching(
        &mut self,
        through: Instant,
        until: WakeUntil,
        stored: impl FnMut(Range<u64>),
    ) -> (Instant, bool);
}
```

Of `sim-engine`, for a core's loop: `TrackedBus::catch_up(&mut self, at: Instant)`. `sim::memory::Code`, which only
`Bus` implements, gains `fn fetch_meets(&self, addr: u32, width: Width) -> bool`. The prototype has these interfaces,
but for the names `catch_up` and `wake_watching` **[M]**.

**This feature's user** is the test master in the tests of `sim-engine` and `sim-model-cortex-m`. `BenchDma` stays eager
until feature 7.

## Invariants
- **`limits-under-a-watch`**, new: a run that starts while a watch stands finds every limit of its context 0 and every
  routine's word the one that serves nothing. A watch set inside a run is met from the next run on, which starts before
  a unit is due, but where [an exception's frame](#limits) set it. No type carries it: words that machine code reads.
  Exit: stale bytes. Tests: the core's cells and the random programs; with the limits left as they are 87 of 371 acts
  differ, with the routines' words left 56, and with the frame's test left out 14 **[M]**; framerun.rs for the frame.
- **`watch-between-runs`** is [6a's](watches.md#invariants). What the engine adds: an access of an instruction that sets
  a watch ends its run before a unit of it is due, so that run's limits may be those from before. An access of an
  exception's frame doesn't, a stated limit. Exit: stale bytes. Tests: a start inside an `STM`; framerun.rs.
- **`write-below-code`** ([the site](../../architecture/access-site.md#invariants-not-enforced-by-types)) widens: on a
  chip with a lazy master a store's limit is a word of the context, which the key's check writes, and a frame's and a
  routine's stay immediates. Its exit and its tests stay, run on such a chip, too, with a frame that reaches code
  translated after its block.
- **`no-code-under-a-watch`**, new: no code that runs was translated from a watched output. Exit: stale code runs.
  Tests: the programs that a master rewrites; a branch to the last halfword of a RAM that a copy still writes.

**[access-site.md](../../architecture/access-site.md#decisions) decides that both limits are immediates,** since the
limit's load is the site's last cost. That stays, but for chips with a lazy master, where the human accepts the load:
CoreMark takes 3.9 % more host cycles there, Embench 3.4 % in the median, a single program up to 9.9 % **[M]**. The text
there gets the exception, with these numbers and this note's reason.

**The unsafe code:** the two new tail calls pass the helper's own arguments on, before anything was read or written, as
the unaligned access's do (`rare-from-scratch`, [route](../../architecture/route.md#invariants-not-enforced-by-types)).

## Limits
- **Every plain access of every program on a chip with a lazy master reads its limit from memory,** for good, also where
  no DMA ever runs. From feature 7 on the bench machine is such a chip.
- **While a watch stands every plain access takes the helper,** on whatever bytes.
- **After an exception's frame in a target's window that starts a lazy transfer, lazy and eager may differ until the
  run's end.** A frame's access doesn't end its run at the frame, as [today](../../architecture/agenda.md#limits). Where
  a later word of the frame runs a callback that wakes the master, the watch is set and the run goes on with the limits
  from before. Its aligned loads then run inline and see what an eager run sees there, whose units haven't woken either.
  An access that takes the helper, an unaligned store for one, catches up first and lands after units that an eager run
  moves later. Only a stack pointer in a peripheral's window gets there, and no known firmware does it. framerun.rs pins
  it: of its three handlers, an aligned load, an unaligned load, and an unaligned store, only the store's runs differ
  **[M]**.
- **Two cores in turns of several cycles:** a core that runs behind the other reads a lazy transfer's bytes as of its
  own instant, where an eager unit, moved in the wake-up of the core that is ahead, shows too early. So it is a limit of
  taking turns, and the lazy side is the right one. In turns of 8 cycles 8 of 40 runs differ so, in turns of 1, 3, and
  50 none of 120; with the lazy units moved where the eager ones are, none of 160 **[M]**. Cores that synchronise at
  their accesses are a backlog idea, `A-cores-sync-at-accesses`.
- **A lazy transfer into code that runs** is as slow as an eager one.

## Risks
- **Host time by layout.** A single program's cycles move by several percent with the code's place in memory, so the
  bounds are medians, and each row above them is named with what was found.
- **The run loop's shape.** A turn of the loop pays one test of the watches before the wake-ups, one after each
  master's, and one at the run's start. An earlier shape had two more, and one that returned the answer through a
  function the compiler didn't inline cost 2 % **[M]**. So the author measures after each step.
- **A start and a fetch at once.** Making transfers eager sets the master's slot. An early prototype did it before the
  wake-ups due, and lost a start that waited in the slot: 34 of 3 000 programs differed **[M]**. After them, none does.

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| the limits in the context, on a chip with a lazy master | the site's immediates there |
| the routine that serves nothing | nothing |
| `may_meet` before the quick path, with 6a's hull of the watches | nothing: today nothing is watched |
| the end of a run at a fetch from a watched output, one that faults included | nothing; it stands in place of `READS_CHANGE` on chips with a lazy master, which was planned |

**Of this note's earlier form, never built, these go:** the stepping version's test of the watches and its bias, the ten
helpers of slow code, `BlockOut::unless_watched` and `begin_copy`, `Layout::slow` with its `Slow`, the cold copy without
a map, and the four changes of `exceptions.md`. The stepping version stays what it is.

## Tests that decide "done"
- **[6a's enumeration](watches.md#the-enumeration), its cells for the core,** in translated code
  ([core.rs](spikes/watches/core.rs)): one table of 371 acts by name. A program starts a copy and acts once, after each
  of 0 to 79 NOPs, so 1 cycle before, at, and after every unit; whole, and cut at every cycle and every seventh. 89 040
  runs, half of them with a hit, no difference **[M]**:

| Axis | Values |
|---|---|
| where the output lies | a memory taken inline, a small one that the routines serve; the source beside it, or in the flash |
| loads and stores | each width at the first, an inner, and the last bytes and just beside, of the input and of the output; unaligned words inside and across both edges; `LDM`, `STM`, `LDRD`, `STRD`; a store and a load, twice |
| registers | the count, once and twice before a load of the output; the stop, alone and before a load; a second start |
| exception frames | `SVC` with the frame in and across the output and the input, its handler loading and storing; a frame whose own word starts the transfer |
| fetches | a call into the output at five places, twice |
| a sleeping core | `WFI` while the transfer starts, SysTick's handler loading and storing |
| an instruction that starts it | an `STM` whose first word is the start and whose others lie in the output |

- **Random programs,** lazy against eager, each whole and in random slices, with registers, cycles, lines, and memory
  compared at every slice and at every halt ([rndwatch.rs](spikes/watches/rndwatch.rs)): loads and stores of each width,
  unaligned ones, `LDM`, `STM`, `LDRD`, starts, stops, conflicts, and a `BKPT` in the middle, past which the host
  resumes. On `BenchDma` as it is on `dma`: 3 000 programs, 290 973 hits, 14 550 halts, no difference; 3 000 more whose
  stores and transfers go into the flash, too, none **[M]**. With the limits left as they are 227 of 500 change with
  their slicing **[M]**, so the test can fail.
- **A fetch past a stale halfword** ([fetchend.rs](spikes/watches/fetchend.rs)): a copy whose output ends at a RAM's
  last halfword, which still holds the first half of a 32-bit instruction, and a branch to it after each of 0 to 79
  NOPs: 240 runs, no difference; with the fault raised at once they differ **[M]**.
- **An exception's frame that starts the transfer and wakes the master** ([framerun.rs](spikes/watches/framerun.rs)):
  the test pins [the limit](#limits), what lazy and eager each give.
- **Programs that a master rewrites** while they run, from instructions in a RAM: 3 000, 49 242 sets, 24 461 transfers
  made eager, no difference **[M]**.
- **A small RAM,** 1 KiB, which the routines serve: 2 400 runs, no difference **[M]**
  ([small.rs](spikes/watches/small.rs)).
- **Halts** 0 to 23 instructions after a start, and `SVC` frames in and beside a running output, 60 programs, whole and
  in slices of 3 cycles: equal **[M]** ([rd.rs](spikes/watches/rd.rs)).
- **Two cores on one bus,** each with its translator, in turns of 1, 3, 8, and 50 cycles: one starts the transfer, both
  load and store its output ([the limit](#limits)).
- **A chip with a lazy master and code in a RAM:** the lowering's tests, lowered.rs and patched.rs, on such a chip.
- **A shared page:** a lazy master's target beside another's bytes; an access to each.
- **No allocation** in a hit and in a run under a watch once warm.
- **The benchmarks:** `./x bench` against the commit before 6a, then with a lazy master listed in the bench machine by a
  patch that isn't committed; both ways of [the goal's table](#goal), and `cycles.py`.

**Tests of others that change,** approved by the human (2026-12-29):
- two literals of `Layout` gain `limits: None`, in `block.rs`'s own tests (`:1696`) and in `sim-arch-armv8m`'s
  `translate/tests.rs` (`:241`). No expected value changes;
- `the_table_lies_at_offset_208_a_multiple_of_its_entries`, in `native.rs`'s own tests, holds the context's size, 65 840
  bytes. The limits, what they are with no watch, and the routines' words go behind the table, so the table's offset
  stays 208 and the size becomes 66 288 on the prototype **[M]**.

With the literals changed the unit and documentation tests of `sim`, `sim-engine`, `sim-arch-armv8m`, and
`sim-model-cortex-m` pass on the prototype with no lazy master, but for that one size **[M]**. `./x memcheck -p
sim-engine` finds no error on it, and neither does valgrind on `rd.rs`'s programs with the transfers lazy **[M]**. The
gate's own tests have no chip with a lazy master yet.

## Texts that become false
| Where | Its new text |
|---|---|
| `access-site.md`, "Write limit" (`:50`), "It's an immediate of the code." | "It's an immediate of the code; on a chip with a lazy master the one that a block's store reads is a word of the context, and the one of an exception's frame stays an immediate." |
| `access-site.md` (`:90`), "A read compares against its range's end" | "**A read compares against its range's end**, `len - bytes`, an immediate: a read never stops below translated code, since reading code changes nothing. On a chip with a lazy master (`Layout::limits`) the end is a word of the context, 0 while a watch stands, so that every read goes to the helper." |
| `access-site.md` (`:92`), "A write compares against its write limit" | "**A write compares against its write limit**, an immediate of the code, which the engine sets into the `BlockOut` before a translation (`BlockOut::set_write_limits`) and the emitter reads (`BlockOut::write_limit`). On a chip with a lazy master a store reads it from the context, where the key's check writes it, 0 while a watch stands (`BlockOut::limit_at`). An exception's frame, one compare for 8 words, keeps the immediate there, less the frame's bytes, behind a test of the context's word for 0." |
| `access-site.md`, "The routines" (`:108`), after "patches in place (`routine::Imm`)" | "While a watch stands the context's six words name a routine that serves nothing." |
| `access-site.md`, "The write limits and the lowering", after "patches the routines' immediates (`Engine::relimit`)" | "; on a chip with a lazy master it writes the context's words, too. The flush stays needed there: a frame's immediate lies in the blocks" |
| `access-site.md`, `write-below-code` (`:228`), "every write limit an immediate of a translator's code, in a block or a routine, lies at or below" | "every write limit that a translator's code compares with, an immediate in a block or a routine, or, for a block's store on a chip with a lazy master, a word of its context, lies at or below"; and "No type carries it: numbers in machine code, from `Code`'s hulls" gains "and in the context" |
| `access-site.md`, Decisions (`:281`), "both immediates" | "both immediates. Why: the limit's load is the site's last cost (...). On a chip with a lazy master both are words of the context, but for an exception's frame. Why: a watch sets them to 0, so one version of the code serves with and without one; the human accepts the load there, 3.9 % of CoreMark's host cycles and 3.4 % of Embench's median" |
| `MapRange` (`block.rs:633`), rustdoc, on where a read and a write are served | gains "On a chip whose limits lie in the context ([`Layout::limits`]) none is served inline while a watch stands." |
| `BlockOut::write_limit` (`block.rs:1032`), rustdoc | gains "On a chip whose limits lie in the context a store reads [`BlockOut::limit_at`] instead, and an exception's frame alone this one." |

`translator.md` and `coding-guidelines.md` (the hot paths) gain what this note adds, and `agenda.md`'s limit of an
exception's frame a link to [this one](#limits); `exceptions.md` doesn't change.

## Steps
One author's work: about 200 lines of code in `sim`, `sim-engine`, and `sim-arch-armv8m` **[E]**, and the tests.
1. The limits in the context, the routine that serves nothing, and the frame's test, on a chip with a lazy master; `./x
   bench` and `cycles.py` with one listed.
2. The helper's test and the general functions' catch-up; the core's cells for loads, stores, registers, and frames; the
   random programs.
3. Fetches: the run's end, a faulted one's too, 6a's `make_eager`, their cells, and the programs that a master rewrites.
4. Host code after a run; two cores; `./x memcheck`, the bench and the host cycles, the docs.

## Decisions
The human's, 2026-12-29 and 2026-12-30, on the design read:
- **The mechanism is confirmed with its measured cost,** CoreMark 3.9 % and Embench's median 3.4 % more host cycles on a
  chip with a lazy master. Why: its simplicity is worth it.
- **The bounds are [the goal's](#goal),** in place of those set for the slow version. Why: they are what the mechanism
  costs, with room for the final code's layout.
- **`Layout::limits` and `BlockOut::limit_at` join the architecture's interface,** the latter taking `sim`'s
  `Direction`. Why: the emitter needs to know where a limit lies, and a direction has a type already.
- **Two literals of `Layout` and the pinned size of the context change** in other authors' tests. Why: a field more, and
  the limits' room behind the table; no other expected value moves.
- **Two cores in turns of several cycles stay a limit.** Why: it comes from taking turns, and lazy is the correct side.
- **An exception's frame that starts a transfer inside a run stays a limit,** pinned by a test. Why: only a stack
  pointer in a peripheral's window gets there, and ending the run at a frame needs a copy of the frame's code.
- **A write limit has two carriers on a chip with a lazy master,** the context's word and the frame's immediate, and the
  lowering keeps its flush. Why: the frame's bound is the limit less the frame's bytes, which no word of the context
  holds.

The human's, 2026-12-28:
- **The core notices a watch by the check that each access makes already,** its limit read from the context on a chip
  with a lazy master. It replaces the slow version of 2026-12-27. Why: simplicity. There is no second version of a
  block, no bias, and no second table of helpers, and a set and a release write words. The human accepts the cost on
  every access of such a chip.
- **Feature 6 is two features,** the bus and the engine: [6a's decisions](watches.md#decisions) hold here, too.

Measured and not taken ([the forms](spikes/watches/forms.md), and [the results](spikes/watches/results.txt)) **[M]**,
but where marked:

| Form | What it costs |
|---|---|
| the slow version: while a watch stands every block's budget test fails and leads to its stepping version, whose accesses test the watches | nothing at a block's access: CoreMark and Embench's median within 0.1 % in host cycles; an idle lazy master up to +0.38 % in `irqbench` and +0.35 % in `dmabench`; under a watch up to +3 % in `copy` and +23 to +35 % in `2d-irq`. A second mechanism in the stepping version, its emitter, and the budget |
| a second engine with no inline access | `copy` +5.4 % under a watch; a second arena, tables, and entry |
| a flush at each change | `copy` takes 26 times as long |
| a flag tested at each site | CoreMark +9.6 % |
| the watches' hull tested at each site | CoreMark +18.9 % |
| the immediates patched in place | 11 000 to 37 000 instructions a change **[E]** |

The human's, 2026-12-27:
- **A running lazy transfer turns eager at a fetch from its output.** Why: a catch-up alone isn't enough there, since
  later units change code that is translated already; and eager is the reference, so it is always right.
- **A chip with a lazy master doesn't set `READS_CHANGE`.** Why: with the turn to eager a catch-up never changes
  translated code, so no load needs an exit.
