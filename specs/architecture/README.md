# Architecture guidelines

The guidelines that every crate of the workspace follows: how to design, write, and test code.
They hold the rules that apply to every part of the simulator, whatever its design.

Read them in this order: the coding guidelines first, since the testing guidelines build on them.

- [coding-guidelines.md](coding-guidelines.md): the coding guidelines: architecture, types, design quality, errors,
  `unsafe`, determinism, runtime hygiene, and the Public API checklist
- [testing.md](testing.md): the test concept and testing guidelines: the five test layers, their oracles, coverage,
  and mutation testing
- [benchmarks.md](benchmarks.md): the benchmark firmware and its tests, the stop protocol of the simulators,
  `./x bench` and the gate's speed check, and `./x bench-reference` with its gates
- [isa-vectors.md](isa-vectors.md): the ISA vectors across crates: what the ISA gives the generator, the files
  between the steps, a run on the board, and the rows of UNPREDICTABLE words
- [translator.md](translator.md): the translator across crates: descriptions to blocks, the code's registers, the
  budget, the exits and chaining, exactness, and the invariants that span crates
