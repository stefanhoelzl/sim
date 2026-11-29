# Feature 5: the switch

Status: agreed (the lead, under R77, R78, and the [clean cuts](../../process/README.md#principles); the design
read's 12 findings folded in; the slots stay until feature 6, R81). Milestone: [handler-tier](README.md).

## Goal
`CortexM` runs the translator, the only executor (R76), and everything only the interpreter needed is deleted.
Done when the milestone's "done when" holds for everything but the slots (README.md, Goal; feature 6 takes them):
- CoreMark and the 19 Embench kernels pass their self-checks with the same guest cycles as today at the start
  trigger, the stop trigger, and the end;
- every stored integer L1 vector that passes today passes on the translator;
- the slicing property passes;
- the gate's speed check counts the translator against a baseline written anew in this feature's commit, the change
  per benchmark in the milestone file against `speed-baseline.toml` at 342053935 (L13);
- the translated code's run loop allocates nothing; the coding guidelines (coding-guidelines.md:145-146, the hot
  path) and testing.md (:117) name the translator where they name the interpreter;
- `./x gate` passes.

## Deleted
- `sim-engine-interpreter`, with its conformance and property tests; its `test-packages` entry in the mutant group
  (Cargo.toml:30-32).
- In `sim-isa-armv8m`: `decode/`, `instr.rs`, `lower/`, `TranslationKey` (lib.rs:333-339),
  `described_by_todays_decoder` and every test of it (feature 4's name-agreement and coverage tests,
  translate/runs/cases.rs:166, runs/mod.rs:243). `costs.rs` keeps `CostClass`, the cycles table, and
  `RefillTooLarge`, whose wording drops the IR (costs.rs:89-92, the model's `m4-refill-fits` at lib.rs:100, 110).
- In `sim`: `sim::ir`, the IR half of `Isa` (`TranslationKey`, `translation_key`, `translate`), and `Isa` itself,
  whose `Slot` moves into `Translate` and whose `CostClass` has no user (exec/mod.rs:29); the executor conformance
  suite (`sim::conformance`, its `TestIsa` and cases, the `conformance` feature); their tests and compile-fail cases;
  the `Slot` doc's IR wording (state.rs:7).
- The `Executor` trait (L23). `CortexM` holds a `Translator<Armv8m>`; `CortexM::new(config, address_space,
  translator)` takes it, since its creation can fail (lib.rs:146-168); `testing::cpu_only(elf)` returns
  `Result<(CortexM, Image), CpuOnlyError>`, an ELF or a host error, its error paths written with combinators
  (testing.md, "Guarantees"); `cpu_only_on` goes; `examples/bench.rs` loses `--executor` and the `translator`
  feature. `Translator::run` is inherent; the doc tests at sim-engine/src/lib.rs:21, sim-isa-armv8m/src/lib.rs:7-27,
  and sim-model-cortex-m/src/lib.rs:66-86 follow. `now()`'s `unwrap_or(Instant::MAX)` (lib.rs:194-198), covered
  only by the test executor `Overrun` today, becomes a pure function tested in `lib.rs`.
- The lockstep property of `sim-engine` (R78.3), with its exceptions (L21, L22) and its filters for the interpreter
  in the slicing property: `agreed()`, `writes_ge`, the DSP-in-IT restriction, BXNS rewritten as BX
  (props/main.rs:217-241), and the coverage test at :722. The regression seeds file stays: it holds slicing cases.

## Kept
- `CoreState`, `Slot`, and `Armv8mSlot` (feature 6 replaces them, R81).
- `TranslationCache`, moved into `sim-engine` as a private type with its only user (lib.rs:52-53, 140, 164),
  `foldhash` and its test (sim/tests/unit/core.rs) with it.
- `Armv8m::reset` (reset.rs) and `it.rs`, as R76 decided; `Translate` and `BlockOut` in `sim::exec`.
- The slicing property, on the translator alone.

## The oracles after the switch
- **The L1 vectors:** `run(file)` runs every vector of every RUN file on the translator (l1/main.rs:467-490), the
  102 `undef_instr` vectors of exceptions.json and the 600 `no_cp` vectors of fp_nocp included; the tables'
  decoding only counts vectors per instruction for `WITHOUT_VECTORS`. The RUN, SKIPPED, and OVERRIDES lists stay.
- **The benchmarks:** phase 1 stores each benchmark's guest cycles at the start trigger, the stop trigger, and the
  end as constants, and asserts that both executors give them; the source is that commit's `./x gate` run, since
  the bench class runs only there (`SIM_BENCH`). Phase 2 deletes the interpreter's run.
- **The unit tests that run on the interpreter with values worked by hand from DDI0553** (sim-isa-armv8m/tests/unit:
  the helpers at main.rs:107-112, 182-200 and about 75 tests in costs, decode, encodings, kinds, power, sequences, and
  system; sim-model-cortex-m/tests/unit: main.rs:92, run, debug, end_to_end, reset; sim-engine/tests/unit/
  conditions.rs:92): ported to the translator, a step being a run at block cap 1 (`with_block_cap`). Only units.rs,
  branches.rs, and their props go with today's decoder. `conditions.rs`'s reference becomes the translator at cap 1,
  whose flags the L1 vectors check, against runs at the full cap: the one oracle of flags kept across a block.

## Other authors' tests (R77.3)
The author lists every test of another author that the switch edits, deletes, or ports, and prepares the edits
uncommitted; the lead commits them in the author's worktree. Expectations that R76.4 (exact at block boundaries)
makes wrong (sim-model-cortex-m/tests/unit/run.rs:44-62) are the lead's edits too.

## Public API (the lead, R77.1, L23)
`CortexM::new(config, address_space, translator: Translator<Armv8m>)`; `CortexM` without a type parameter;
`testing::cpu_only(elf) -> Result<(CortexM, Image), CpuOnlyError>`; `Translate` with the `Slot` type; the deletions
above. `RunEnd` keeps its four ends.

## Tests that decide "done"
- The benchmarks' self-checks and their stored cycles, on the translator.
- Every vector of every RUN file passes on the translator.
- The slicing property, the ported unit tests, and the units of features 2 to 4.
- The speed check against the new baseline; the change per benchmark in the milestone file.
- `cargo machete` and `cargo deny` with the dependencies gone; the link check, and a `git grep` for each deleted
  path and item outside `legacy/` and the finished milestones' notes, with no hit.

## Risks
- The stored cycles are the only cost oracle left; a wrong cost class in an emitter the benchmarks don't reach goes
  unseen, as it did for the interpreter's classes.
- Porting about 100 unit tests to runs at cap 1 changes how they step; the L1 vectors, run the same way, are their
  check.

## Added and deleted
Added: the stored benchmark cycles; `CpuOnlyError`; the new speed baseline. Moved: `TranslationCache` into
`sim-engine`. Deleted: as above.
