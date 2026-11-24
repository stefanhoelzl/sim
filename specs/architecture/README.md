# specs/architecture

The guidelines that every crate of the workspace follows: how code is designed and written, and how it's tested.
They hold the rules that apply to every part of the simulator, whatever its design.

Read them in this order: the coding guidelines first, since the testing guidelines build on them.

- [coding-guidelines.md](coding-guidelines.md): the coding guidelines: architecture, types, design quality, errors,
  `unsafe`, determinism, runtime hygiene, and the Public API checklist
- [testing.md](testing.md): the test concept and testing guidelines: the six test layers, their oracles, coverage,
  and mutation testing
