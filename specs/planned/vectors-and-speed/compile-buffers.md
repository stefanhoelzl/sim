# Feature 12: compiling allocates nothing

Status: agreed by the human (2026-11-30); the design read's seven findings folded in, its three questions decided by
the human. Milestone: [vectors-and-speed](README.md).

## Goal
Compiling a block costs about 20 000 host instructions, 20.5 % of a whole run over all 20 benchmarks, and 2 533 684 host
instructions of CoreMark's bench window (47 % of its compiling and dispatch) are the allocator, `memcpy`, and `Vec`
growth (feature 5's report). Done when compiling a block allocates nothing once the translator is warm, nor does the
rest of a run (below), those instructions in CoreMark's window are gone but for the copy into the arena, compiling joins
the hot paths of the coding guidelines' "Runtime hygiene" (coding-guidelines.md:144-147) with its test, and `./x gate`
passes with the speed check's counts lower (a new baseline, the change per benchmark in the milestone file).

## Every allocation on the compile path, and its end
- **The box per instruction** (sim-macros/src/instruction.rs:198, sim/src/desc/translation.rs:19,
  sim-isa-armv8m/src/translate/mod.rs:50, 129, 135): the lowering returns `Box<dyn Translation>`. Instead, the lowering
  returns a `Copy` value (the word, the effects, the cost, and a generated `emit: fn(u32, &mut Emitter)` that decodes
  the word again onto the stack), which a block's item keeps (the human, after phase 1). This changes the interface
  `#[instruction]` generates, in sim-macros, sim, and the ISA.
- **The ISA's per-block lists:** `form`'s items (mod.rs:238), `liveness` (mod.rs:291), the emitter's cold list
  (emitter.rs:76, 106, whose capacity `mem::take` drops at :157), and `locs` (flags.rs:305): fixed arrays bounded by
  the block cap (`BLOCK_CAP`, 48), liveness a field of the item, no collect at flags.rs:305, and the cold list with a
  stated bound. `with_block_cap` (lib.rs:160) accepts no cap above 48.
- **The engine and `BlockOut`:** the clone of `layout.saved` on every slow call (block.rs:471) goes; the cold buffer
  keeps its capacity (block.rs:538); the translation cache reserves room up front for as many blocks as the arena
  holds (cache.rs:38, the human).
- **The assembler:** dynasmrt 3.2.1's `drain()` commits and clears the labels, relocations, and ops while keeping
  their allocations (no fork); `new_with_capacity` reserves the code bytes, dynamic labels, and relocations up front,
  bounded from the cap (a block of the cap is under 128 KiB, arena.rs:14).

## Public API (the human)
- `BlockOut` owns the one `Layout` (it moves from `Translator.layout`; a flush replaces it); `BlockOut::new(layout)`
  reserves the buffers; `clear(&mut self)` makes it ready for the next block; `finish(&mut self)` returns the code as a
  small wrapper over dynasmrt's `drain()` that carries its length (the human, after phase 1), which `Arena::place` takes
  in place of a slice. No base address: block code uses only relative relocations, so `new`'s base goes. `Finished`
  goes, with its re-exports (exec/mod.rs:8, sim/src/lib.rs:20). The ISA's `placeholder` (translate/mod.rs:311-327)
  follows.
- The lowering interface `#[instruction]` generates (above).

## Tests that decide "done"
- Compiling allocates nothing, by `allocation_counter::measure` as `the_steady_state_allocates_nothing` (sim-engine
  tests/unit/main.rs:627) does: after a small warm-up block, blocks with a slow call, an IT or conditional block, a
  cold load and store, and a block of the cap, all below the cache's reserve.
- A block compiled into a `BlockOut` that has just compiled another gives the same bytes as in a fresh one.
- The rest of a run allocates nothing either, each by the same measure after a warm-up: `CortexM::run_until` with
  its stops, resumes, and breakpoints; a slow-path load and store (`slow_load`, `slow_store`, and the address
  space's lookup behind them); a run that ends in a fault and one that raises. Where one allocates, this feature
  removes it (the human, 2026-11-30).
- The ISA vectors, the stored benchmark cycles, and slicing unchanged; the speed check's counts lower; overhead.py's
  compiling phase measured again, the allocator's share named.

## Risks
- The lowering's interface change touches every instruction's generated code; the ISA vectors are its check.
