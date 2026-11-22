# Determinism

Crates: `sim-time`, `sim-periph`, `sim-machine`, `sim-engine`
Read first: [Threading](threading.md), [Time model](time-model.md)

The same firmware and the same inputs give an identical run. A run depends only on the machine description, the
firmware image, and the inputs the host gives at fixed simulated times; it never depends on the wall clock, on
hash order, on thread timing, or on how the host splits a run into calls.

```text
 description ──┐
 firmware ─────┼──► machine thread: event queue ordered by (time, insertion) ──► identical run
 host inputs ──┘    (pin_set_at: at a simulated time, logged in host_inputs)
                                     │
                                     ▼
                            snapshot / restore (models are plain serde data)
```

## Concepts
- **Host input**: a value the host gives the machine at an absolute simulated time, such as a host pin drive set
  with `Machine::pin_set_at`. The machine logs it; `Machine::host_inputs` returns the log.
- **Event queue**: `EventQueue` in `sim-time`; events of equal time pop strictly in insertion order.
- **Snapshot**: `Machine::snapshot` and `Machine::restore`; a model's whole state is its struct, so a snapshot
  is the serialized structs.

## How it works
- One thread runs the machine; see [Threading](threading.md).
- The event queue orders events by time and then by insertion sequence, so equal times never race.
- A host input names its simulated time, which must be later than the machine's current time. Inputs of one
  time take effect in call order in that instant's commit phase. Splitting a run into several `run_for` calls
  changes nothing.
- The machine is built by one typed path, so the same description gives the same slot order and the same
  machine; see [machine description](machine-description.md).

## Guarantees
- Applying the logged host inputs to a fresh machine of the same description replays the run exactly. The test
  `split_runs_and_a_replay_of_the_host_inputs_give_the_same_edges` in `sim-machine` holds this.
- Models hold no state outside the simulator: the `Peripheral` trait requires `Serialize`, `DeserializeOwned`,
  and `Send`, so a model cannot hold a host handle.
- Models use no wall clock, no hash order, and no thread of their own: `clippy.toml` disallows `HashMap`,
  `HashSet`, `Instant`, `SystemTime`, and `std::thread::spawn`.
- The guest behaves the same with any number of compile workers; `--lockstep` makes background compilation
  itself deterministic. See [JIT configuration](execution.md#combinations-of-the-options).

## Limits
- Record and replay of a whole session and reverse debugging are not built; host pin inputs are the only logged
  input kind.
- Execution is unpaced only: Rust code drives the machine with `Machine::run_for`. Real-time pacing is not
  built.

## Decisions
- Same firmware and same inputs give an identical run. Why: it makes runs reproducible.
- External inputs enter only at fixed simulated times and are logged. Why: runs are reproducible, and a replay
  needs only the log.
- No peripheral runs on a thread of its own.
- Models hold no state outside the simulator, enforced by trait bounds. Why: every model can be snapshotted.
