# Feature 12: compiling with reused buffers

Status: agreed by the human (2026-11-30); the design read next. Milestone: [vectors-and-speed](README.md).

## Goal
Compiling a block costs about 20 000 host instructions, 20.5 % of a whole run over all 20 benchmarks, and 47 % of
compiling and dispatch in CoreMark's bench window is the allocator, `memcpy`, and `Vec` growth (feature 5's report).
Done when compiling a block allocates nothing once the translator is warm, the report's compile share falls, and
`./x gate` passes with the speed check's counts lower (a new baseline, the change per benchmark in the milestone file).

## How
Today each block makes a fresh `BlockOut` (crates/sim/src/exec/block.rs:339-345: a new `VecAssembler` and a new cold
`Vec`), clones the engine's `Layout` (crates/sim-engine/src/lib.rs:317, which holds a `Vec` of regions), returns its
code as a new `Vec<u8>`, and the engine copies it into the arena. The translator instead:
- keeps one `BlockOut` and resets it for each block (the assembler's buffer, the cold buffer, the labels), with room
  for the largest block reserved up front;
- passes the layout by reference;
- copies the finished code into the arena from the reused buffer, with no `Vec` of its own.

The design read checks whether dynasmrt's `VecAssembler` can be reset without a new allocation, and whether the
emitter allocates elsewhere per instruction.

## Public API
`BlockOut` gets a reset (`clear(base)` or the like) in place of a new value per block; its users are the engine and
the tests. The exact signature goes to the human.

## Tests that decide "done"
- A test that compiles blocks with a counting allocator, as the run loop's no-allocation test does, and finds no
  allocation per block after the first.
- The ISA vectors, the stored benchmark cycles, and slicing unchanged; the speed check's counts lower.

## Risks
- dynasmrt's assembler may not reset its label tables without allocating; then a small wrapper or a fork's patch,
  which goes to the human.
