# Model reference

Reference pages for authors of peripheral models and of machine descriptions: how to write a model as a
`#[model]` module, how its ports wire it to other models, how it describes time, and how its tests drive it.

Read the pages in this order: the model first, then its ports and its time, and the tests last.

## Files
- [model.md](model.md): the `#[model]` module, the description and its parameters, cells, register fields, read and
  write methods, effects, reset, and memoization
- [ports.md](ports.md): outputs, inputs, reactions, port arrays, connectors, the pin pair, and wiring in the machine
  description
- [time.md](time.md): instants and time spans, timelines, clocks, counters, stamps, latches, and steps
- [testing.md](testing.md): testing a model with `Harness`, the ports of the test core, and L3 requirement tests
