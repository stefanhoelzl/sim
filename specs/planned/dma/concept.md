# DMA: other masters, lazy transfers, and watches

Status: planning; agreed by the human (2026-12-19, [Decisions](#decisions)), with the milestone read's findings
decided. Milestone: [dma](README.md).

A DMA is a bus master beside the core. Firmware observes its transfers exactly: the bytes in RAM, the running
address and count registers, the flags, and the interrupt lines, each at every instant. A transfer between plain
memory runs no code per unit: the framework moves its bytes only when something observes them, or when the transfer
ends. A transfer that reaches a callback runs one bus access per unit at that unit's instant.

```text
                       ┌──────────── start: Transfer ──────────►┌───────────┐
 ┌───────────┐         │                                        │ framework │──► watches
 │ DMA model │◄─ done(now) -> Progress ── catch-up ─────────────│           │──► moves units, shrinks
 └───────────┘         │                                        └───────────┘      the watches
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
- **Catch-up:** the framework asks the model for its progress at `now`, moves the units that became due, and shrinks
  the watches.
- **Watch:** a range of plain bytes whose accesses of one direction first run a catch-up. The framework owns watches;
  `MemoryView::RANGES` stays constant.
- **Transform:** `Copy`, which the framework runs as a copy, or `Model(kind)`, a method of the model's type that the
  framework calls with the input slices and the output slice.

## Lazy or eager
When a channel starts, the framework follows its ranges through the bus's route. A DMA's transfer meets no stage of
the core: no SAU, no MPU, and no cache.

| Case | Kind |
|---|---|
| any unit reaches a callback | eager |
| every unit in plain bytes, and the channel below the break-even | lazy |
| every unit in plain bytes, and the channel past the break-even | eager |

A callback needs its own instant: the model behind it has state at that instant, and the signals it sets are
delivered then. A catch-up runs later, so it can't run a callback. A transfer partly in plain bytes and partly in
callbacks is eager as a whole. An eager unit reads or writes the plain side directly, since it runs at its instant
anyway; its cost is the callback and the run's end at the unit's instant.

**The break-even:** watched accesses cost a catch-up each, so a channel whose memory the core touches often runs
cheaper eager. Legacy measured the same trade-off between page flags and the agenda per step
(`FAILED_APPROACHES.md`, "One mechanism for DMA page visibility": a circular ring on the stack page cost 286 k against
566 k host instructions eager; break-even about 14 core accesses per step). Its number came from legacy's costs and
doesn't carry over; feature 7 measures the break-even on `dmabench`'s worst cases and sets the switch from it. Until a
measured break-even exists, every channel in plain bytes stays lazy.

## A lazy transfer
```text
 start     model ──► Transfer { inputs, output, units, unit size, stride, transform }
           framework: watches on the output (reads, writes, fetches), the inputs (writes), a list's next
           descriptor (writes); translated code the output overlaps is discarded
           model: wake-ups at its planned instants
 watched   framework ──► done(now) ──► Progress { read, written } ──► units moved ──► watches shrunk
 access    then the access, served as plain
 end       wake-up at the end ──► done(end) = all ──► framework moves the rest, releases the watches
           model: TC flag, interrupt line
```

- **The schedule:** the model's position formula, `done(t)`, and its planned instants (half, end, error, circular
  wrap) as wake-ups. An access at instant `s` runs before the units of `s`, so `done(s)` counts the units before `s`,
  and a unit is visible from `s + 1` (`FAILED_APPROACHES.md`, "A transfer step made visible at its own instant": a
  deadline at the step's own instant hung the run loop). The model re-plans when the rate changes: another channel
  starts or stops, the clock changes, SUSP, RESET.
- **The model's state per channel:** its registers as of the last catch-up, that instant, the rate since, and its
  watch handles. Running addresses and counts are computed at a read, as a timer computes its counter. The model
  holds no bytes.
- **Source writes:** the framework catches up before the write lands. Units read before `now` were moved at the
  catch-up, so the write misses the destination; units not read yet carry the new value later. No record per byte:
  the shrinking watch is the record.
- **Units in flight:** `read` runs ahead of `written` by the FIFO's depth. The framework holds the units read and not
  yet written in a small buffer per channel.
- **Overlap:** where inputs and output overlap, the framework moves units in unit order; elsewhere in one copy.
- **Errors:** the framework checks both ranges' routes at the start, so a bus fault at unit `k` is a planned instant.
- **Circular mode:** the watch covers the whole buffer and doesn't shrink; each wrap is a planned instant.

## Translated code
A lazy transfer's output changes bytes after their instants, while code translated from them may keep running
without any access. So:
- at the start, translated code that the output overlaps is discarded: the transfer overwrites it anyway;
- a fetch from a watched output catches up first, so the translator reads the bytes of its instant;
- the framework's writes at a catch-up are bus writes, and their answer reaches the core's code tracking;
- a catch-up can run inside a load, so a chip with a lazy master sets `Bus::READS_CHANGE`, and its load sites pass
  their exit ([the patched exit](../../architecture/access-site.md#the-patched-exit)). This changes the generated
  code of those chips' loads; the benchmark measures it.

## Who runs the model
A wake-up, a callback, and a view write each run with `&mut` of the region and of a model in `C::State`. A catch-up
needs the DMA model and the region too, so model code never calls a catch-up or issues a transfer itself:
- a wake-up returns the transfers it issues, and the framework runs them;
- before it runs a callback or a wake-up whose window overlaps a watch, the framework catches up the watch's channel.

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
The site compares an access against immediates ([the site](../../architecture/access-site.md#the-site)): a read
against its range's end, a write against its write limit. A write limit already falls at run time: a translation
below it lowers it with a counted flush
([the lowering](../../architecture/access-site.md#the-write-limits-and-the-lowering)). No limit lies in the context.
A watch therefore changes generated code in one of two ways, which a spike at feature 6's start measures on
`dmabench`'s phases:
- **a flush** when a watch is set or released: no cost while no channel runs, but firmware that reprograms a channel
  per small transfer flushes per transfer;
- **a check in the context**: every site compares against a watch held in the context, a cost on every access
  whether a channel runs or not.

The spike also decides how several watches map: per channel an output, inputs, and a descriptor, and two channels at
once. Its result sets the milestone's target for the benchmarks without DMA; where neither way pays, the channel runs
eager ([Lazy or eager](#lazy-or-eager)).

Every writer of plain bytes meets the watches: the core, another master, and a model's write through its `View`. A
view write comes from a callback or a wake-up, so it is on the cold path already. Models that write their own plain
bytes, such as a message RAM, and DWT and debugger watchpoints are later users of watches.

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
- feature 6: the watches, as a master's model sets them;
- feature 7: `Transfer`, `Progress`, `done`, and `transform`.

## Limits
Estimates, each measured before a feature relies on it:
- a watched access costs a helper call and a catch-up, about a register access (`dmabench`'s phase of a core poll on
  the output, in feature 7);
- an eager transfer ends the run at each unit's instant; fast ones (timer registers at 375 k beats/s) stay costly
  (the H periph phase, in feature 5);
- the cost of a watch in the generated code, flush or check (the spike, in feature 6).

## Decisions
The human's, 2026-12-19.
- Watches owned by the framework; `MemoryView::RANGES` stays constant. Why: the bus and the translator rely on
  constant ranges, and watches serve every master and later watchpoints.
- How a watch reaches the generated code, a flush or a check in the context, is the spike's at feature 6's start, with
  eager as the fallback. Why: the site's limits are immediates, so neither way is free.
- A transfer partly in plain bytes and partly in callbacks is eager as a whole. Why: no firmware is known to cross
  from RAM into registers in one transfer.
- The description once at the start, the progress at each catch-up. Why: the ranges and the transform don't change
  during a transfer, and the framework derives the watches from them.
- Translated code a lazy output overlaps is discarded at the start, and a fetch from a watched output catches up
  first. Why: code runs without accesses, so a catch-up alone comes too late.
- A channel turns eager past a break-even that feature 7 measures; legacy's number isn't taken. Why: the trade-off
  is legacy's, the costs are the new engine's.
- The bus leaves the core. Why: the bus is the chip's, and the core is one master among several.
