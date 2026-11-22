# Snapshots and replay

Crates: `sim-machine`, `sim-periph`, `sim-cortex-m`, `sim-periph-stm32`
Read first: [core and machine](core-machine.md), [determinism](determinism.md)

A snapshot is the state of a machine at a quiet point. `Machine::restore` puts it back in place, into a machine
built from the same description, and a run from there gives what the original run gave. The host-input log
records every call by which the host fed the machine, so `Machine::replay` makes a recorded run again from a
machine built from the same description. Snapshots hold state only: the JIT cache, the probes, and the host's
attachments stay out.

```text
 Machine::snapshot ──► Snapshot { fingerprint, end, system, core, slots, nets }
                                    │ to_bytes (postcard)
 Machine::restore ◄── decode every part first ◄── from_bytes
   │ executor: core and registers, guest memory, pending stop; JIT cache flushed
   │ system fields, every model with its stamps and anchors, pin nets, CPU clock, agenda
   ▼ probes get Attached
 InputLog: [ LoggedCall { called, after, call } ... ] ──► Machine::replay(&log)
```

## Concepts
- **`Snapshot`** (`sim-machine`): the state of a machine at a quiet point. `Snapshot::to_bytes` and
  `Snapshot::from_bytes` give and read its bytes in the snapshot format, postcard (`sim_periph::state`); they read
  back only in a build of the same version.
- **Fingerprint**: the description a snapshot belongs to: every slot's name and model type, the guest memory
  regions, and the numbers of clock nets and pin nets.
- **Quiet point**: no slot has a `touch` (no oscillation dropped an instant) and nothing is due at or before
  the current time.
- **`InputLog`** (`sim-machine`): the host-input log. Each `LoggedCall` holds the machine's time at the call
  (`called`), how the last run before it ended, if one exists (`after`), and the call. An entry's position,
  its index since the build of the machine, is its sequence key.

## How it works

### Taking a snapshot
`Machine::snapshot()` between runs holds:
- the fingerprint and the end of the last run;
- the system's own fields: the time, the machine-wide order counter, the CPU position, `Book::changed`, the
  input log's position, how the last run ended, and the CPU's held access ([Held accesses](#held-accesses));
- the core with its guest registers, and every guest memory region;
- the last run's pending stop (the `Stop` and its program counter, not the core's event, so the core's trap type
  needs no serde) and the count of Debug-state exits;
- every model (`Instance::save_state`), the core included, with its cells, its register words included (a model
  serializes its words, not its register image, so the format holds no image), its place in the order of the
  instant ([instants](instants.md#the-order-of-actions-in-one-instant)), each sampled input's last sampled value
  and pending change instant, each noted input's buffered changes with their instants, and the stream items it
  keeps for its receivers; every wire and pin net (`NetState`, pending host inputs included); and the instant of each lone pin's
  last resolution, where a lazy pin's next resolution walks its drive from.

The content is the format: a snapshot of a build with another content fails to restore with a `SnapshotError`, as a
snapshot of another version does.

The machine refuses a snapshot with `SnapshotError::NotQuiet` outside a quiet point, and while a host request or a pin
`set` waits in the queue: that call would be in the log but not in the state.

### Held accesses
An access that answered with a latency or a stall holds its master until it completes or repeats. A snapshot
holds the CPU's hold (the instant its access completes or its stalled instruction runs again, where the hold has one)
and the instant of the last repeat, so a restore inside a latency or a stall resumes the core where the original
run did. It also holds the cells a held stall's attempts read, which the restore lists again, so a change of one
repeats the access as in the original run. An access that waits out a latency stops its instruction, which runs again
at the completion: the snapshot also holds that stopped instruction, its first start, the walk a step's latency paused
(in a form of the framework's, with the access as the CPU issued it), and the log of its accesses' answers, so a
restore inside the latency resumes the walk and runs the instruction again as the original run did. A harness's access
holds the test core only inside the harness's call, so the machine refuses a snapshot with `SnapshotError::NotQuiet`
while such an access holds the test core.

### Restoring
`Machine::restore(&snapshot)` checks the fingerprint (`SnapshotError::Mismatch` for another description, and for a
paused walk that doesn't fit the chain it names) and decodes every part before it restores the first, so a refused
snapshot changes nothing. Then, in order:
1. the executor: the core and its registers, guest memory, and the pending stop; the JIT cache and the `CODE`
   page flags flush, and the breakpoints go to the JIT again;
2. the system's fields;
3. every model (`Instance::restore_state`) with its cells, its stamps, its anchors, its sampled and noted inputs,
   its retained stream items, and the anchored clocks its clock inputs hold, which keeps the instance's
   consumed-output set; each model, the core in step 1 too, takes its place in the order of the instant first, and
   the work of the restore itself takes none, so the operations after it continue the order where the run that took
   the snapshot left it; its triggers whose guard holds and its pending samplings get their next change after the
   restore instant scheduled; the restore writes each cell in place and marks every cell written, and the restored
   register words go into the model's own register image, which the engine maps, so no mapping changes;
4. the pin nets, and the instant of each lone pin's last resolution;
5. the cycle times of the processor clock, from the anchored clock the core's restored input holds;
6. every model's next changes of its consumed outputs and a deferred writer's ranges (`Instance::relink`);
7. the agenda, the engine cache, and the page view (`System::tables_changed`), which clears every kind of the
   register images;
8. the probes get `Attached` again, and their accesses may mark the core changed; the accesses are part of the
   restore, not events of the run, so they take no place in the order of the instant.

### Derived state
No framework hook restores derived model state, and the model API has no extra method for it. Two models derive
state:
- `CortexM`: the core computes the highest pending exception, the execution priority, and the `ICSR` summary at
  each call from the exception state; only the count of set bits that `ExceptionBits` keeps isn't serialized, and
  its decoding recomputes it from the words.
- GPDMA: the channel sets (`Masks`) are a cell of the model, which `Model::sync` keeps up to date, so they're
  snapshot state and a restored model has them as saved.

A quiet point has nothing due, so the first `on_event` after a restore may come later without effect.

### Replay
Every host call that feeds the machine (a probe request through `Machine::host_request`, a host pin's
`Machine::pin_set_at` or `Machine::pin_set`) is one entry of the log, in call order. `Machine::replay(&log)`
runs to each entry's time, or on to a recorded early stop such as a halt in debug state, and makes the call
again, so a machine built from the same description does the same run. A request made from another thread to
stop a run isn't host input and isn't logged ([stopping a run](../../crates/sim-machine/README.md#stopping-a-run)).

The log isn't snapshot data: its entries are type-erased host calls without serde. A snapshot carries the
log's position `p` and how the last run ended; a restore restarts the log at `p`, so a restore plus the suffix
of a recorded log from `p` on is the recorded run. Requests still queued at a restore belong to the restored
timeline and go into the log again.

## Details and edge cases
- A `set` of a host pin is due at the current time and taken at the next step of a run, also while the core stays
  halted; a `set_at` is later than the current time.
- Probes aren't snapshotted. After a restore every probe gets `Attached` and initializes again, as a debugger
  unplugged and plugged in; semihosting answers unknown file handles with an error.
- After a restore, a trigger and an output's next change come first strictly after the restore instant: the
  framework derives the timer queue from the restored cells and anchors ([timelines](timelines.md#snapshots)).
- A stream's retained items and a sampled input's pending change are snapshot state, so a restore loses no value
  in flight.

## Guarantees
- A run from a restored snapshot gives the same result as the original run (`sim-machine`
  `tests/machine/snapshot.rs`, `src/machine/snapshot_tests.rs`).
- A replay of a recorded log gives the recorded run (`tests/machine/pins/input_log.rs`).
- A refused snapshot or restore changes nothing.

## Invariants not enforced by types
- **`snapshot-part-own`**: a restore hands every part (the executor's core part, each slot's state, each pin
  net's state) the value its own `decode` made from the same snapshot, so each `restore` takes a value of its
  own type. Not enforced: the parts are of different types behind `dyn Executor`, `dyn Instance` and
  `dyn Resolving`, so a decoded value travels as `Box<dyn Any>` from `decode` to `restore`; the machine decodes
  every part before it changes any, and a snapshot of another description fails there. Guard: `sim-machine`
  `src/machine/snapshot_tests.rs` `a_snapshot_of_another_description_is_refused`,
  `a_part_that_does_not_read_back_is_refused_and_changes_nothing`, `a_net_state_that_does_not_read_back_is_refused`.
  Exit: a typed decoded snapshot (one `Decoded<P>` per part, made by `decode` and consumed by `restore`).

## Limits
- Snapshots don't cross versions of the simulator.
- Taps, pin taps, warnings, and the recorder's counts and profile are the host's: they stay on the machine across a
  restore (the flush of the restore counts and keeps the counts of the code it frees) and aren't in a snapshot.

## Decisions
- Restore in place, into a machine built from the same description, state only. Why: the description and the
  host's attachments need no serialization.
- Postcard is the snapshot format. Why: one compact, serde-based format for every model.
- The snapshot format changes with its content, with no reader of an older one. Why: the simulator has no
  external users, and a snapshot of an older build fails with an error instead of a wrong state.
- The model recomputes derived state, without a framework hook. Why: the model API stays unchanged.
- The input log isn't in snapshots; snapshots carry its position. Why: host calls are type-erased, and the
  calls before the position are part of the restored state.
