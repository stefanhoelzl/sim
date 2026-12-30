# DMA: other masters, lazy transfers, and watches

Status: planning; agreed by the human (2026-12-19, [Decisions](#decisions)), with the milestone read's findings
decided. Milestone: [dma](README.md).

[Interceptors](interceptors.md) replace this file's watches (the human, 2026-12-30): the concept of a watch, the
section [Watches](#watches), "the bus refuses the watch," the public API of features 6a, 6b, and 7, and the decisions
about watches. A range is refused nowhere: a transfer that reaches bytes it can't move lazily is eager. What holds:
the masters, lazy or eager, the schedule, the units in flight, the overlap of transfers, translated code, and the
transforms, which feature 11 builds.

A DMA is a bus master beside the core. Firmware observes its transfers exactly: the bytes in RAM, the running
address and count registers, the flags, and the interrupt lines, each at every instant. A transfer between plain
memory runs no code per unit: the framework moves its bytes only when something observes them, or when the transfer
ends. A transfer that reaches a callback runs one bus access per unit at that unit's instant.

```text
                       ┌──────────── start: Transfer ──────────►┌───────────┐
 ┌───────────┐         │                                        │ framework │──► watches
 │ DMA model │◄─ done(now) -> Progress ── catch-up ─────────────│           │──► moves units
 └───────────┘         │                                        └───────────┘
       │               │                                              ▲
       └─ wake-ups ────┘ (half, end, error, wrap)                     │ a watched access: the core's
          in the agenda                                               │ read, write, or fetch; another
                                                                      │ master; a model's view write
```

## Concepts
- **Master:** what issues transfers on the bus: the core, and each DMA. The machine owns the bus, not the core
  ([The bus leaves the core](#the-bus-leaves-the-core)).
- **Unit:** what a DMA moves in one step, for example a GPDMA beat or a DMA2D pixel.
- **Lazy transfer:** a transfer whose inputs and output are plain bytes of the chip's views, moved by the framework
  in bulk at a catch-up.
- **Eager transfer:** a transfer where each unit is one bus access at its instant.
- **Transfer description:** what a model hands the framework at a lazy transfer's start: its input ranges, its output
  range, the unit count, the unit size, the stride, and the transform.
- **Progress:** the units read and the units written by an instant; the model's answer at a catch-up.
- **Catch-up:** the framework asks the model for its progress at `now`, and moves the units that became due.
- **Watch:** a range whose accesses first run a catch-up: a lazy transfer's output, both ways, its inputs, for writes,
  and its master's whole target, both ways. The framework owns watches; `MemoryView::RANGES` stays constant.
- **Transform:** `Copy`, which the framework runs as a copy, or `Model(kind)`, a method of the model's type that the
  framework calls with the input slices and the output slice.

## Lazy or eager
When a channel starts, the framework follows its ranges through the bus's route. A DMA's transfer meets no stage of
the core: no SAU, no MPU, and no cache.

| Case | Kind |
|---|---|
| any unit reaches a callback | eager |
| a range in a target with a callback, a model, or a reaction, though its own bytes are plain | eager |
| every unit in plain bytes, the output in a target with nothing attached, each input in one or in a flash, whose only functions are write callbacks | lazy |

A callback needs its own instant: the model behind it has state at that instant, and the signals it sets are
delivered then. A catch-up runs later, so it can't run a callback. A transfer partly in plain bytes and partly in
callbacks is eager as a whole. An eager unit reads or writes the plain side directly, since it runs at its instant
anyway; its cost is the callback and the run's end at the unit's instant. A transfer from or into a target with a
function of its own is not lazy, since the function may see the target's bytes at a unit's instant: the bus refuses the
watch, and the transfer runs eagerly.
A flash's write callback isn't run by a read, so a copy out of flash is lazy
([the refusal](watches.md#setting-and-releasing)).

**Where firmware's DMA falls** ([the study](dma-report.md)): about 85 % of its votes are eager, transfers to and from
peripherals; only copies between memories and 2D operations are lazy, and no firmware touches one of those while it
runs but one, NimBLE's CCM, whose output the core reads. So the eager path's cost per unit is the milestone's main speed
target, and a watch is for correctness: firmware rarely meets one. Legacy's trade-off between page flags and the agenda per step (`FAILED_APPROACHES.md`, "One
mechanism for DMA page visibility") has one small firmware case here, and no channel switches between the kinds by
measure. Firmware does DMA into code, from loaders through an SD card's DMA (NuttX's ELF loader, Zephyr's LLEXT):
eager writes, which reach the core's code tracking as every master's writes do.

## A lazy transfer
```text
 start     model ──► Transfer { inputs, output, units, unit size, stride, transform }
           framework: watches on the output (reads, writes, fetches), the inputs (writes), a list's next
           descriptor (writes); translated code the output overlaps is discarded
           model: wake-ups at its planned instants
 watched   framework ──► done(now) ──► Progress { read, written } ──► units moved
 access    then the access, served as plain
 end       wake-up at the end ──► done(end) = all ──► framework moves the rest, releases the watches
           model: TC flag, interrupt line
```

- **The schedule:** the model's position formula, `done(t)`, and its planned instants (half, end, error, circular
  wrap) as wake-ups. A unit moved at instant `s` is visible to a core access at `s`: `done(s)` counts the units up
  to and at `s`, as the agenda runs a model's wake-up at its instant before the core's accesses at it
  ([the agenda](../../architecture/agenda.md#guarantees)), and as hardware does, an access's instant being the edge
  at which its instruction starts. Legacy's run loop hung on a deadline at a step's own instant
  (`FAILED_APPROACHES.md`, "A transfer step made visible at its own instant"); the agenda has no such deadline. The
  model re-plans when the rate changes: another channel
  starts or stops, the clock changes, SUSP, RESET.
- **The model's state per channel:** its registers as of the last catch-up, that instant, the rate since, and its
  watch handles. A read callback of the model answers a running address, a count, or a status from this state alone,
  not from the access's instant, as a timer's counter does. It may assume that the state is that of the last unit an
  eager transfer would have moved before this read: while a transfer runs lazily, the framework watches the model's
  whole target, so an access there catches the model up before the callback
  ([how](watches.md#a-lazy-masters-own-registers)). The model's author names and calls nothing for it. The model holds
  no bytes.
- **Source writes:** the framework catches up before the write lands. Units read before `now` were moved at the
  catch-up, so the write misses the destination; units not read yet carry the new value later. No record per byte:
  the count of units moved is the record. A watch stays whole until the transfer ends.
- **Units in flight:** `read` runs ahead of `written` by the FIFO's depth. The framework holds the units read and not
  yet written in a small buffer per channel.
- **Overlap:** where inputs and output overlap, the framework moves units in unit order; elsewhere in one copy.
- **Errors:** the framework checks both ranges' routes at the start, so a bus fault at unit `k` is a planned instant.
- **Circular mode:** the watch covers the whole buffer; each wrap is a planned instant.

## Translated code
A lazy transfer's output changes bytes after their instants, while code translated from them may keep running
without any access. So:
- at the start, translated code that the output overlaps is discarded: the transfer overwrites it anyway;
- a fetch from a watched output turns the transfer eager: the run ends before the code runs, the framework catches up,
  and each later unit is a bus write at its instant, whose store reaches the core's code tracking. A catch-up at the
  fetch alone isn't enough, since later units change code that is translated already;
- so a catch-up never changes translated code, and a chip with a lazy master doesn't set `Bus::READS_CHANGE`: no load
  needs an exit for it.

The mechanism is [the engine's note's](watches-engine.md#fetches-and-the-code-tracking).

## Who runs the model
A wake-up, a callback, and a view write each run with `&mut` of the region and of a model in `C::State`. A catch-up
needs the DMA model and the region too, so model code never calls a catch-up or issues a transfer itself:
- a wake-up returns the transfers it issues, and the framework runs them;
- before it runs a callback of a lazy master's own target, a reaction on it, or its wake-up, the framework catches up
  that master, and every lazy master before a flash's write callback. No other function's window can overlap a watch,
  since a set refuses such targets.

Bench peripherals that share one state, as `BenchPeripherals` does, meet both rules: a beat to `SETCLR` runs after
the DMA's own operation ended.

## Transforms
`Copy` serves equal widths. `Model(kind)` serves work on the units: in a chip's DMA, for example, GPDMA's padding,
packing, and byte exchange, or DMA2D's blending, pixel format conversion, CLUT lookup, and fill (no input). The method
is statically dispatched on the model's type, for example `fn transform(&self, kind, inputs: &[&[u8]], out: &mut
[u8])`, and reads model state such as a CLUT through `&self`. Why not a closure: one returned from the catch-up borrows
the model against the bus's region, and a boxed one allocates. Background and output in the same buffer (a blend in
place) work, since each unit reads before it writes, in unit order.

## Watches
The site compares each access against a limit ([the site](../../architecture/access-site.md#the-site)): a read against
its range's end, a write against its write limit. On a chip without a lazy master both are immediates of the code, as
today. **On a chip with one they lie in the context, and while a watch stands they are 0.** Then every plain access
misses, takes the cold path and the helper that a missed access takes today, and the helper tests the watches: one that
meets a watch first catches up. So there is one version of the code, and a set and a release write a few words of the
context before the next run. Nothing is flushed or translated again.

The price is a load at every access of a chip with a lazy master, also where no transfer ever runs: CoreMark 3.9 % and
Embench's median 3.4 % more host cycles, single programs up to 9.9 %, while the host instructions of both rise by 0.5 %
at most ([measured](watches-engine.md#goal) on the prototype). The human took it for its simplicity. A slow version of
each block, its stepping version, run alone while a watch stands, costs such programs nothing; it was designed,
measured, and not taken. So were a flush at each change, which makes `copy` 26 times as long, and a test more at each
site, CoreMark 9.6 to 18.9 % more host instructions ([the forms](spikes/watches/forms.md)). The bounds are the engine's
note's ([goal](watches-engine.md#goal)).

A bus holds up to 64 watches: per channel an output, inputs, and a descriptor. Where a watch finds no room, or conflicts
with another transfer, or lies in a target with a callback, a model, or a reaction, the transfer runs eagerly. Only an
input may lie in a target whose callbacks are all of writes, a flash.

Whoever can reach a watched range meets the watches: the core and another master. A model can't: its `View`
reaches its own target's bytes alone, and no watch lies in the target of a model. DWT and debugger watchpoints are later
users of watches.

## The bus leaves the core
A DMA issues its transfers through the same `Bus::read` and `Bus::write` as the core; the targets and the transfer
don't change. Two things do:
- the bus leaves `Core`: the machine owns it, `Translator::run` takes it beside the core, and a DMA's operations get
  it too. The DMA's model lives in `C::State`, which the bus holds, so the framework, not the model's own call, makes
  its transfers ([Who runs the model](#who-runs-the-model));
- a master's write reaches the core's code tracking as a wake-up's stores do today: `Core::wake` checks `Code::woke`
  (`sim-engine/src/lib.rs:151-161`), which feature 4 extends to every master's writes. The alternatives were a hook,
  a type parameter of `Bus::write` called in the leaves of targets with code, or the machine routing every other
  master's writes through the core's write.

The users: the DMA, a master on equal footing with the core; later a debugger (backlog `A-debug-interface`), a debug
port being a master the same way, and chips with several cores. The design comes from memory-access's `bus.md`, "A
second master" (`specs/planned/memory-access/bus.md` at `53b89502d`).

## Public API
What a peripheral or board author writes against, agreed word for word in each feature's design note:
- feature 4: `Core::new`, `Core::bus`, `Core::bus_mut`, and `Translator::run`, and the machine that owns the bus;
- feature 6a: nothing, its items are hidden, since feature 7's `Transfer` gives the framework the watches;
- feature 6b: nothing for a peripheral's author; for an architecture's, a field of `Layout` and `BlockOut::limit_at`,
  the limits of a chip with a lazy master ([the note](watches-engine.md#interfaces));
- feature 7: `Transfer`, `Progress`, `done`, and `transform`.

## Limits
Estimates, each measured before a feature relies on it:
- an access that hits a watch costs a catch-up beside the helper's call, about 360 host instructions without the bytes'
  move on the prototype; no firmware but NimBLE's CCM hits one, so no phase measures it;
- an eager unit costs a wake-up and, today, the run's end at its instant; timer-paced bursts reach 2.4 M beats/s
  inside a frame (the study, DShot), so feature 5's note finds how to cut that cost, measured on `periph` and
  `message`;
- on a chip with a lazy master every plain access reads its limit from memory; while a watch stands, every plain access
  takes the helper: `2d-irq`, whose core works on plain bytes meanwhile, +17 % on the prototype;
- a poll of a lazy master's register while its transfer runs costs about 180 host instructions more, without the bytes'
  move ([measured](watches.md#what-a-poll-costs)).

## Decisions
The human's, 2026-12-19 but where a date says otherwise.
- Watches owned by the framework; `MemoryView::RANGES` stays constant. Why: the bus and the translator rely on
  constant ranges, and watches serve every master and later watchpoints.
- A watch reaches the generated code through the check that each access makes already: on a chip with a lazy master its
  limit lies in the context, 0 while a watch stands (2026-12-28; it replaces the slow version of each block of
  2026-12-27, which had replaced the choice between a flush and a check in the context). Why: simplicity, one version of the code;
  the human accepts its cost on every access of such a chip ([the note](watches-engine.md#decisions)).
- While a master has a lazy transfer, its whole target is watched, by the framework (2026-12-28; it replaces the
  catch-up before each callback of the master's target on a path of its own). Why: no obligation on the model's author,
  and no special handling of a DMA's registers.
- A watch doesn't shrink, and stands until its transfer ends (2026-12-27; it replaces the shrinking watch). Why: every
  plain access takes the helper while a watch stands, so shrinking would save only a catch-up that finds nothing due.
- A watch in a target with a callback, a model, or a reaction is refused, and its transfer runs eagerly (2026-12-28; it
  replaces the watch that a model's view write meets). Why: a lazy transfer is then only between plain bytes with
  nothing attached, and eager is the reference, so refusing is always right. An input in a target whose only functions
  are write callbacks, a flash, is admitted (2026-12-28): reading it runs none of them, and copies out of flash are
  common.
- A transfer partly in plain bytes and partly in callbacks is eager as a whole. Why: no firmware of the study crosses
  from memory into registers in one transfer ([the study](dma-report.md)).
- The description once at the start, the progress at each catch-up. Why: the ranges and the transform don't change
  during a transfer, and the framework derives the watches from them.
- A model's read callback answers a count, an address, or a status from its state, not from the access's instant
  (2026-12-28; it replaces the count computed at a read). Why: another master may read it at a unit's own instant,
  before that unit moves, and only the framework knows that order.
- Translated code a lazy output overlaps is discarded at the start. Why: code runs without accesses, so a catch-up
  alone comes too late.
- A running lazy transfer turns eager at a fetch from its output and at a conflict with another transfer (2026-12-27; it
  replaces the catch-up before a fetch, and `READS_CHANGE` on chips with a lazy master). Why: later units change code
  that is translated already, and eager is the reference, so it is always right.
- No break-even switch; the eager path is the main speed target, and the worst cases no firmware has (a buffer on
  the stack's page, a read of a 2D output while it runs, a lazy transfer into code) are correctness tests only. Why: the study
  found about 85 % of firmware's DMA eager, and no firmware touching a lazy transfer while it runs.
- The bus leaves the core. Why: the bus is the chip's, and the core is one master among several.
