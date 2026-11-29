# Feature 6: the typed core state

Status: agreed (the lead, under R77 as R82 extends it, and R81; the design read's 9 findings folded in).
Milestone: [handler-tier](README.md).

## Goal
The core state is a plain `#[repr(C)]` struct with a named field per register, in place of `CoreState<S>`, the
`Slot` trait, and `Armv8mSlot` (R81). The translator's code addresses it by offsets from `core::mem::offset_of!`.
Done when the milestone's "done when" holds in full (README.md, Goal: "the slot enum ... deleted"), with behavior
unchanged: every test of feature 5, the L1 vectors, the benchmarks' stored cycles, the slicing property, and the
speed check pass, the speed within the gate's 2 %, no new baseline.

## The state
- `sim_isa_armv8m::Armv8mState`, `#[repr(C)]`, `Clone`, `Copy`, `Debug`, `Default`, `PartialEq`, `Eq`: one field
  per entry of today's `Armv8mSlot` (slots.rs, `COUNT` 36), named for the register in DDI0553's words, each with the
  doc its slot has today. The pc is a field of its own, `pc` (today `CoreState` holds it apart), not `r[15]`, which
  reads as the pc plus 4 [DDI0553 §B3.3 p.72]; R0 to R12 are `r: [u32; 13]`, with `sp`, `other_sp`, `lr` named.
- Each field is a `u32`: the generated code writes these words, so a field typed as an enum could receive a value
  that names no variant; the values keep their `TryFrom` (`ExecutionState`, `Exception`, ...). Narrower types are
  backlog item `A-state-field-types`.

## Public API (the lead, R77.1 as R82 extends it)
- `Translate` gets `type State: Copy + Debug` in place of `type Slot`, and `fn set_pc(state: &mut Self::State, pc:
  u32)`, through which the engine writes the pc it holds after each exit (sim-engine/src/lib.rs:335; the exits and
  the miss stub keep the pc in the context, block.rs, stubs.rs:70), so the engine knows no field.
- `load_map` gives each mapped register's byte offset in the state (`&'static [usize]`, today word indices);
  `BlockOut::word(&self, index)` becomes the associated `const fn BlockOut::field(offset: usize) -> i32`, the
  displacement from `BlockOut::STATE`, which the stubs reuse in place of their copy (stubs.rs:29-37). `Translate`'s
  `# Safety` (block.rs:146) says "within `size_of::<State>()`".
- `Core<I>`'s `state` is `I::State`, its pointer taken as `&raw mut core.state` beside the address space's, never
  through a reference; `CoreState`, `Slot`, and their `Index` impls are deleted from `sim`.
- `Armv8mState`, public, its fields public; `Armv8mSlot` deleted; `InvalidSlotValue` becomes `InvalidStateValue`;
  `CortexM::state()` returns `&Armv8mState`.

## Tests
- Every test of the tree at feature 5's tip passes with its assertions unchanged. A test that uses a slot as a value
  takes a field accessor (`fn(&mut Armv8mState) -> &mut u32`) in its tables (translate/runs/mod.rs:87,
  runs/system.rs, sequences.rs, sim-engine/tests/unit/main.rs, l1/main.rs:137 `REGISTERS`, unit/reset.rs:36
  `SLOTS`); a per-slot loop of comparisons becomes one `assert_eq!` of the whole state, which is no weaker. No
  test keeps a slot enum of its own.
- The L1 harness and the slicing property's divergence report (props/main.rs:303, over `words()`) change shape: a
  register by its field; the report names the field that differs.
- The edits of other authors' tests are drafted by the author uncommitted and committed by the lead (R82); the
  diff read checks that no assertion changed or weakened.
- The contract between the state and the generated code is tested by the slicing property and the L1 vectors
  (FAILED_APPROACHES.md:148), not by a comparison of `offset_of!` with itself.

## Changed and deleted
- `native.rs:57` (`words: *mut u32`, `WORDS`, the SAFETY text at :122): a state pointer.
- Deleted: `CoreState`, `Slot`, `Armv8mSlot`, `BlockOut::word`, the stubs' `word()`, `sim/tests/unit/core.rs`'s
  `CoreState` test, and the slot-to-index code.
- The crate docs (sim-isa-armv8m/src/lib.rs:1-3) and the doc tests (sim-isa-armv8m/src/lib.rs:7-27,
  sim-model-cortex-m/src/lib.rs:66-88) name the fields.

## Risks
- A field order different from today's slot order changes offsets only; the speed check measures any effect.
- The volume of mechanical test edits: one lead commit, checked by the diff read.
