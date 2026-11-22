# Instants and nets

Crates: `sim-machine`, `sim-periph`, `sim-iface`
Read first: [ports](ports.md), [laziness](laziness.md#lazy-reconciliation)

An instant is the work of the machine at one simulated time, in zero time. It runs in one pass: each due model's
actions run once, in a fixed order, and the instant's changes commit together at its end. Across models a committed
change reaches its receivers one instant later at the earliest: a sampled input at an edge of its sampling clock, a
polled input through its source's timeline, read where the receiver needs it. A receiver sees the settled value of
the instant, as a register sees its inputs at a clock edge, so no value shows a zero-duration glitch and the result
doesn't depend on the order of the slots. Latencies that firmware can see have an explicit model, with triggers.

```text
 instant at t:
 repeat
   fire the next due entry (a slot's actions, a sampling, an output change, a probe wakeup, host pins)
   the commit       the instant's value changes taken at once: wires and pin nets resolve,
                    sampled inputs keep a change for their sampling, noted inputs store it,
                    stream items wait for their receivers
   the quiet point  the commit of clocks: anchors continue, changed clocks reach their inputs
 until nothing is due at t
```

## Concepts
- **Single pass**: the actions of one model at one instant run once each: its bus accesses first, then its hardware
  actions (reactions and triggers) in the order of their methods in the source. At an instant after 0
  ([timelines](timelines.md#triggers-on-timelines)), a trigger whose timeline an earlier action of the instant
  changes at that instant runs once, after that action.
- **Commit**: the net change of each value output at the end of its instant, handed to its wires, the pin nets,
  and the receivers; a change raised and lowered in one instant is no change.
- **Quiet point**: no due entry remains at the instant; the commit of clocks runs here: the anchors of the touched
  slots continue, and each changed clock output reaches the clock inputs of its wire
  ([one source per clock](timelines.md#one-source-per-clock)). The instant goes on if a renewed trigger is due or
  a consumer took a clock.
- **Sampling**: a sampled input keeps a change and takes it at the `k`-th edge of its sampling clock after the
  change, where its reaction runs; a delivered value equal to the last one runs nothing ([ports](ports.md#delivery)).
- **Noted input**: a polled input whose receiver acts at its own next event, such as the core's interrupt lines:
  the commit stores the line, the instant, and the level, with no reaction, and the receiver's own line logic
  takes them at its next event.
- **Pin net**: the wire of the pin pairs on one pin, resolved by the value type's `Resolve`
  ([machine description](machine-description.md#pin-nets)).

## How it works

### The order of actions in one instant
- The CPU's accesses at an instant come before the hardware actions due then: an executing core makes its
  accesses at its position before the events due there, and a run's budget ends at the first cycle after the next
  event ([the run loop](core-machine.md#the-run-loop)). So a flag that hardware sets at `t` stays set when the CPU
  clears it at `t`, and a read at an item's arrival instant takes the item before it.
- Among the hardware actions due at one instant, the slots that master the bus come first, in slot order, then
  the others, in slot order. A model masters the bus when one of its actions or its `#[catch_up]` method takes
  `bus`. So a bus master's beat into a target at `t` comes before the target's own action at `t`, whatever their
  slots.
- One model's actions at one instant keep source order: its reactions and triggers in method order. A later
  action sees the writes of an earlier one. A trigger runs at most once per instant.
- The key of each entry of the event queue carries this order, derived from state, so a split run and a restored
  run give the same order ([timelines](timelines.md#details-and-edge-cases)).
- Each model numbers its operations at one instant in the order they run, its bus accesses before its hardware
  actions; that number is the place a stamp records. A middleware step that another master's access runs is a bus
  access of the step's own model, numbered in that model's order like any bus access that reaches it at that instant,
  whatever handler runs the access. The framework's bookkeeping (a core's run hook and calls,
  the end of an instant, a restore), whose count depends on the split of a run, takes the place of the last
  numbered operation and numbers nothing. The place is snapshot state, so a run restored at an instant continues
  its order where the run that took the snapshot left it ([snapshots](snapshots.md#restoring)).
- `Harness::same_instant` keeps the same order: the register accesses first, in their order, then the hardware
  actions due at the instant.

### The commit
The commit hands every changed value output to its receivers at once: the values of the wires, then the levels of
the pin nets it resolves. A sampled receiver keeps the change for its sampling and schedules nothing more for later
changes before it; a polled receiver reads the source's timeline when it needs a value, so a view over it goes red
at the commit; a noted receiver stores the change. No reaction runs in the commit. So a reaction that reads several
inputs sees all of their delivered values, whatever the slot order of their senders. A deferred writer catches up
before its input changes.

Clock derivation stays in the commit: a clock input's value is the producer's anchored clock at the commit, so a
derived clock has no delay; a reaction to it, through a `Sampled<Clock>`, runs at its sampling.

### Self-wires
An output wired to an input of its own model is a wire like any other. A change reaches a sampled input at its
sampling, at least one edge later, so a follower settles and an inverter toggles at each sampling edge. At the build
the join evaluates the source with the input at its default, and the input holds that value
([ports](ports.md#joining)).

### Pin nets
A drive output of a pin net is a value output. The commit copies its committed drive into the net's party (parties
sorted by port, the flatten order) and marks the net dirty. After the deliveries of the commit, each dirty net resolves
over all its drives at once (`Resolve::resolve`) and delivers the result to every level input only when it changed,
so drivers that change in one instant give no glitch. Every net starts dirty, so a pull applies at the start. A pin
in no net resolves its own drive, like a net with one party; one with a polled input half and no tap resolves only
at a read of its level, a tap added to it, the start, and a reset of its model.

The machine cuts a ring of pin drives that a guest write closes at run time: the drive out of the first node it may
cut on the ring in (slot, port) order leaves the net whole, its net keeps the drive's last value, and the cut node's
model gets `Warning::DerivationCycle`. When the ring opens, the machine puts the drive back and hands it once; a
restore cuts the same drive again. A drive put back during a commit of clocks continues the instant, so its wire
resolves in the next commit of the same instant. The machine never cuts a clock net. A contention is a delivered level (`DigitalLevel::Contention`), and the reader
traces it. Net state (drives and last level) is machine state, serde, and no model's, so an SoC reset leaves it
alone.

### The start
The start computes the initial values before anything due at time zero fires: the clocks commit until quiet, then
every wired input joins its source with no reaction, and the clocks that moved rejoin only what reads them
([ports](ports.md#the-start)). So a connected input holds its connected value, and a clock input its producer's anchored
clock, when the first trigger, the core's first `on_event`, or the first access sees it. Unconnected inputs read
their value type's default.

### Instance operations
An instance (`sim-periph`) runs the model's actions of an instant, lists its value outputs with a net change against
the last committed value, and counts them as committed at the commit; it keeps a stream's items until every watched
receiver sampled them. At the end of an instant it empties its buffers. Dropping the rest of an instant leaves the
changed value outputs pending for the next commit.

## Details and edge cases
- An instant dropped at a run's end leaves its slots touched, so the next instant commits the changes they keep
  pending and commits their anchors and clocks from the model state.
- Every stimulus of a `Harness` is an instant of its own; `same_instant(|i| ..)` runs several stimuli in one, so the
  harness and a board agree.
- Without pin nets a commit pays one empty test for them.

## Guarantees
- Receivers see only settled values; a stream's items are never merged.
- Every reaction sees all its inputs settled (`sim-machine` `src/instant_tests.rs`,
  `every_reaction_of_a_commit_phase_sees_all_its_inputs_settled`).
- The build joins every wired input with no reaction (`src/description/delivery_tests.rs`,
  `a_build_joins_every_wired_input_with_no_reaction`).
- The result of an instant doesn't depend on the slot order or the order of `to` calls in a description.

## Invariants not enforced by types
- **`light-catch-up`**: a catch-up of a deferred writer without `exact` (before a handler of the model, an access
  passing its target's Reconcile step, the end of a run) changes only memory and the writer's private state: no
  event, stream item, warning, restore, trigger, covered range, or cell that a value or timeline output reads. Reason:
  `#[catch_up]` takes `&mut self` to advance the writer's progress, and that borrow reaches the timers, the streams,
  the cells the outputs read, and the `Deferral`; no type separates them. Exit: deferred writers and `#[catch_up]`
  go, and GPDMA's beat engine runs on a transfer master that owns the transfer state apart from the model
  ([transfers](../planned/reactive-state/docs/reference/model/transfers.md)), so no catch-up of model code remains.
  Product code has no check. Guard: tests read what the catch-up's operations wrote that the framework acts on,
  through the read-only inspection seam `InstanceOf::logged_since` (`sim-periph`
  `src/instance/catch_up_tests.rs`: a well-behaved writer writes none of it, and writers that push on a stream, arm
  a trigger, change their covered ranges, or write what a value output reads show it there; the field of a writer
  that keeps its ranges after going exact shows that), and the DMA batch on/off and deferred-writer equivalence
  tests compare from outside ([deferred writers](machine-description.md#deferred-writers)).

## Limits
- Bus nets, which decide at the time points of their protocol (I2C, SPI, CAN, USB, Ethernet), are future work
  ([interface nets](../planned/interface-nets.md)). Pin nets deliver at the commit of the same instant.

## Decisions
- One pass per instant, and one commit of all value changes at its end. Why: the hardware's flip-flops take their
  inputs at a clock edge; per-round commits show delta glitches (SystemC, VHDL), and immediate depth-first calls
  (QEMU, Renode) show glitches and recurse.
- Across models, a change reaches a reaction one instant later at the earliest, at a sampling. Why: every hop of a
  loop between models advances time, so no loop needs a bound, and a synchronizer is where the hardware has one.
- The commit stores every input before any reaction runs. Why: a reaction that reads several inputs sees one
  consistent state.
- Nets are framework objects, not parties. Why: parties only drive and hold no net state.
- Input delays of real hardware (GPIO synchronizers, EXTI edge detection) are receiver behavior. Why: the pin
  net is a wire, without protocol time.
