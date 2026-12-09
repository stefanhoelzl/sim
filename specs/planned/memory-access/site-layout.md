# Feature 18: the fast path's site at main's wall time

Status: done (2026-12-08): the diff read accepted 478d007ea, the gate passing there; the edits of other authors'
tests approved by the human; wall time inside Decision 4's check ([Speed](#speed)). Milestone: [memory-access](README.md). It builds on feature 17 as built
([fast-path.md](fast-path.md)); the code it cites is memory-access's at 1efde2143. Evidence: the
[spike](spikes/site-layout.md), its prototype on branch `feature-18-proto`.

Oracle tests: 1efde2143 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-bench/tests/benchmarks/` (`flushes.rs` among them, whose counts this feature changes: drafts for the
human, [below](#tests-that-decide-done)).

## Goal
Feature 17 counts main's instructions but runs slower in wall time, all of it in generated code: its site loads its
limit and the region's address from 64 KiB above the stack pointer and reaches the bytes at a 32-bit displacement. This
feature gives the site main's shape. Done when:
- the context's words of the site lie after the budget, before the indirect table, at 8-bit displacements;
- a read compares against its range's end as an immediate, a write against its write limit as an immediate of the code
  written, in a block for a memory and in the routine for a small range; no write limit lies in the context or the
  table;
- each memory has one base word, its host address, and the access reads `[rdx + rcx]`;
- a translation below a writable plain range's limit lowers it with a counted flush, and the lowered limit stays;
- the [targets](#speed) hold, the oracle tests pass but for the flush counts the human agrees, and `./x gate` passes.

Out: the slow call's shape; `B-site-callback-answer`.

## Public API
`MemoryView`'s `# Speed` section (crates/sim/src/memory/view.rs:97, fast-path.md:76), its sentence "A write at or above
code translated from the target calls the bus." becomes, word for word as the human agrees it:

```rust
/// A write at or above the lowest byte of the target that the core has run code from calls the bus; the first run of
/// code below that byte discards the translated code once.
```

## What changes
| Today (1efde2143) | Becomes | Crate |
|---|---|---|
| `Context`: the table at 96, then `region`, `map: [MapWords; 8]`, `routines` (native.rs:81-124) | `budget`, then `host: [u64; 8]`, `routines`, then the rest of the header, then the table | sim-engine |
| `MapWords { read, write }` (native.rs:130-133), `limit_at`, `REGION` (:279-295) | the memories' host addresses alone; `host_at(k)` | sim-engine |
| the routines' table entry: host address and six limits, 32 bytes (map.rs:110-130) | `TableEntry { host: u64 }`, 8 bytes, what a read needs | sim-engine |
| a routine leaf's `cmp ecx, [rip + limit]` (routine.rs:202-235) | `cmp ecx, imm32`: a read's the range's end, a write's its limit; `Routines::imms`, each write limit's offset, patched in place | sim-engine |
| `refresh` writes the limits after each translation (map.rs:233-283), `moved`, `writable`'s lows (:299-321) | `refresh` writes the hosts and the table at a full refresh only; `Map::write_limits(&Code)` | sim-engine |
| `Code`: ranges emptied by a change (code.rs:91-175) | `Code::hull`, per target the hull of every range translated since the core's creation, kept by `changed`; `Code::fold` after a translation; `Code::lowered`, a fresh key | sim-engine |
| `Engine::block` and `compile` write and place (lib.rs:568-680) | write, fold, and where a limit falls: lower, flush, write again, then place ([Lowering](#lowering)) | sim-engine |
| `MapRange { at, read_limit, write_limit }` (block.rs:486-499), `Layout::region` (:477) | `MapRange { base, len, access, host }`; `BlockOut::set_write_limits`, `BlockOut::write_limit(k, width)` | sim |
| the site, `access_memory` (memory.rs:151-188) | `cmp ecx, len - bytes; ja` or `cmp ecx, write_limit(k, width); jae`; `mov rdx, [rsp + d8]; mov eax, [rdx + rcx]` | sim-isa-armv8m |
| `REACH`, the 2 GiB rule (map.rs:29-31, :167-170) | deleted | sim-engine |

**The immediate's interface.** `Layout` is built once per translator (lib.rs:508), so it can't carry a limit that
falls. The engine sets the memories' write limits into the `BlockOut` before a translation, only where they changed
(`BlockOut::set_write_limits(&[[u32; 3]])`), and the emitter reads `BlockOut::write_limit(k, width)` for memory `k`
of the map. A small range's limits live in the routines' code, patched at the arena's write map.

## Lowering
After a block's fetches widened `Code` (`Engine::write`, lib.rs:587-605) and before `place` (lib.rs:607), the engine
folds the core's translated ranges into its hulls. Where a hull grew, it computes every write limit from the hulls:
a range's bytes below the hull of the first of its parts that holds code. Where a limit is below the one the
translator's code holds, it takes the new limits, gives the core a fresh code key (`Code::lowered`, the ranges kept, as
at a flush of a full arena), and runs the key check (`check`, lib.rs:548), which flushes the cache, counted in
`stats.flushes`; it patches the routines' immediates and writes the block again, whose fetches grow no hull. The chain
guard (`chain`, lib.rs:917-935) compares `stats.flushes` around `block`, so a lowering inside it leaves the exit
unpatched. Every translator of the core holds the old key and flushes at its next key check, where it takes the limits
from the core's hulls: the limits are the core's, never one translator's. The hulls only grow, so each limit only falls
while the core lives, and a lowering happens about once per range ([Decision 6](#decisions)).

## Invariants
- **`write-below-code`**, rewritten (and fast-path.md:244-249 with it): every write limit an immediate in the code of a
  translator, in a block or a routine, lies at or below the lowest byte of its range's targets in the hull of the
  ranges the core has translated. No type carries it: numbers in machine code, from `Code`'s hulls. Sites:
  `Engine::translate`, the fold after each block's fetches and the lowering before `place`; `check`, the limits from
  the core's code at every fresh key; `rewrite_routines`, the patch of the routines' immediates; the emitter's
  `write_limit`. Exit: a block written with a limit above code translated later, a store served into translated code,
  stale code running. Tests from outside: the code-in-RAM firmware at every slicing (oracle), the flush counts, a
  store at and just below the limit after a lowering, two translators of one core ([Tests](#tests-that-decide-done)).
- The read limit is the range's end, `len - bytes`: a read never stops below translated code, since reading bytes of
  translated code changes nothing; a read callback's change of code reaches the core through `Bus::read`'s `Change`.
- The base word: `host[k]` is the region's address plus the memory's offset, written at every full refresh, which a new
  region always gets.
- `routine-carry`, `patched-exit`: unchanged.

## Tests that decide "done"
- **Oracle tests**: unedited, but `flushes.rs`; the fast path off gives the same observations.
- **The flush counts** (drafts for the human, each +1 from one lowering, measured on the prototype):
  - `flushes.rs:50` `code-ram-loaded` 2 → 3: its first block in SRAM is its lowest, one lowering;
    `flushes.rs:51` `code-self-modifying` 79 → 80: the same, one lowering; the module's derivation gains the term;
  - the engine's test chips whose code lies in a writable plain range, the first translation from it one lowering:
    `callbacks.rs:197` 2 → 3, `:229` (7, 0, 1) → (7, 0, 2), `:245` third 0 → 1, `:275` 0 → 1; `code.rs:221` 1 → 2,
    `:248` (1, 2, 0) → (1, 2, 1), `:284` 0 → 1, `:731` 1 → 3 (the original's lowering, then the clone's, whose hulls
    start empty); `patched.rs:108`, `:182`, `:193`, `:239`, `:285`, `:324` 1 → 2 (each for a memory and a small range);
    `wide.rs:183`, `:195` 1 → 2; `windows.rs:171` 1 → 2;
  - `windows.rs:190`, `:217`: `changes` reads a flush as a change of code, and the probe's first translation lowers;
    the test translates its probe once before its first write, its claims unchanged;
  - unchanged: `callbacks.rs:165`, `:293` (their deltas start after the first translation), `conditions.rs:138-139`
    (code in a range plain for reads alone), and every benchmark's window (no flush).
- **New**, the author's: the listing check of the read's immediate, the write's immediate, and `[rdx + rcx]`
  (site.rs:49-121 and the test layout, tests.rs:238-291, drafted with them); a test that the read limit is the range's
  end, each width; and for Decisions 5 and 6, as the prototype's `lowered.rs`:
  - a block translated before a lowering is gone, and a translation above the limit lowers nothing;
  - a second translator's lowering reaches the first: its store into the second's code changes the code;
  - a change of code keeps the lowered limit: the block written again lowers nothing, its store just below is served;
  - a store at the limit and just below it after a lowering (patched.rs's `below_and_at`, run after it);
  - `chain` after a lowering inside `block`: no patch, the run goes on;
  - wipes bounded per firmware: `membench-code` flushes 4 times, none inside its window.
- **The context's size**, `the_table_lies_at_offset_96_a_multiple_of_its_entries` (native.rs:1033): the offset and the
  size change, the claim (16-aligned) unchanged.

## Speed
- **Wall time**, measured (2026-12-08) by `./x bench-reference` under its gates and its 50 ms pause before the window,
  feature 18 against main's runner (`--sim-runner`, 9c5e37f5a), one accepted run each, on mains power: coremark -1.3 %,
  the 20 Embench kernels from -2.9 % to +1.0 % (`nsichneu`), median -2.0 %; inside the coarse check of
  [Decision 4](#decisions). Without the pause, cubic, aha-mont64 and nbody fell into a slow state (+18 % cycles, the
  same instructions) at the same rate on main and here: the host core's branch-predictor state carried into the window;
  an idle of 20 ms or more before the window removes it. The ad-hoc measurements that led to this feature are the
  [spike's](spikes/site-layout.md#why-the-feature-feature-17s-wall-time).
- **Instructions**, the bound: `generated` equal to feature 17's tip on every benchmark, and each window within +0.05 %
  of it (the prototype: -0.03 to +0.03 %, CoreMark +0.01 %); the 22 within 2 % of main as before.
- **Flushes**: none inside any benchmark's window; `membench-code` 4 outside it.

## Steps
1. The tests: the listing check, the read limit, the lowering tests, the flush counts as drafts.
2. The context's layout and the base word; `Layout::region` and `REACH` deleted.
3. Reads against the range's end; the routines' read leaves; `TableEntry`.
4. Writes against the translation's limit: `Code::hull`, the lowering, the routines' patch, `BlockOut::write_limit`.
5. The profile's window flushes ([Decision 7](#decisions)); `./x bench --write`; the A/B of `./x bench-reference`.

## Risks
- **A lowering per new lowest code byte**: firmware that runs code ever lower in RAM, a loader, flushes each time; the
  count is bounded by the code's addresses, not by its runs.
- **A core's limits follow it**: a translator shared by cores takes each core's limits at its key check and lowers again
  for a fresh core (`code.rs:731`'s 3).
- **Wall time is noisy**: the target waits for the A/B mode.

## Mechanisms added, each with what it replaces
The base word: the region's word and the memory's displacement. The read's immediate: the context's read limits and the
table's. The write's immediate and the lowering: the context's and the table's write limits, the refresh after each
translation. The hull: the ranges as a limit's source.

## What it deletes
`Context::region`, `MapWords`, `Layout::region`, `BlockOut::region`, `MapRange::at`, `read_limit`, `write_limit`,
`limit_at`, `REACH`, `Map::lows`, `moved`, `writers`, the refresh's visit after a translation, and the table's limits.

## Decisions
The human's, 2026-12-07, recorded as taken:
1. **The layout**: the site's context words before the indirect table, at 8-bit displacements where they fit.
2. **Reads against a constant limit**, the range's end as an immediate.
3. **One base word per memory**, the region's offset folded in.
4. **The target**: `./x bench` no worse than feature 17's tip; the 22 within 2 % of main in instructions; the seven
   maps as accepted; and in wall time, as a coarse check, no benchmark slower than main's sim entries beyond
   `./x bench-reference`'s precision, about 10 %, under its gates. The human, 2026-12-07: `./x bench-reference`
   compares against the competitors, where 10 % is enough; builds of sim are compared by instruction counts. (It
   replaces "no benchmark more than 2 % slower than main in wall time", which one gated run per benchmark can't
   measure.)
5. **Every write limit an immediate of the code written** ("B, made complete"): memories and small ranges alike; a
   translation below a limit lowers it with an ordinary, counted flush. Why: the write limit's load was the last cost
   (the spike). Like `FAILED_APPROACHES.md:406-409` it flushes the whole cache, but once per new lowest byte, outside
   every benchmark's window (4 on `membench-code`'s whole run); unlike :410-411 the limit isn't learned at misses but
   carried from the core's code; and :412-415, a memory-form compare that doesn't macro-fuse on Zen 4, is the cost it
   removes.
6. **The lowered limit is kept** across later wipes. With point 3 of the design read the mark lives in the core's code:
   kept until a new core or a clone (confirmed by the human, 2026-12-07).

The human's, 2026-12-07, as the author recommended; with them the public sentence (Public API) and the drafted
flush counts of other authors' tests are agreed:
7. **The profile counts the window's flushes**: `./x bench`'s profile refuses any flush in the run, as a
   block map that isn't whole; `membench-code` lowers 3 times after `BKPT #2`, which empties the map. The profile
   writes the block map at `BKPT #2` and refuses only a flush between the triggers. Against: no change, and
   `membench-code` leaves `./x bench`.

## Changes by the author
Each from the author's work, 2026-12-07; the drafted edits of other authors' tests the human approved through the lead.
1. **Drafted edits beyond the list**, each forced by what the note deletes, claims kept: the unit tests' layout in
   `crates/sim/src/exec/block.rs` loses `region`; four unit tests of `map.rs`: the second memory's `host` offset in
   place of its limits' offsets, the table's entries of 8 bytes written once, the write limits from
   `Map::write_limits` on the hulls in place of the refresh's, and `Code::below` on the hull.
2. **The follow-on flush counts** of the listed tests in `code.rs`: :224 3 to 4 and :249 (1, 2, 0) to (1, 2, 1), the
   lowering counted on; :251 (3, 4, 1) to (3, 4, 3) and :253 (3, 4, 2) to (3, 4, 5), the second core and the clone
   each a key flush and a lowering of their own; :309 (RAM, 1) to (RAM, 3), a second lowering, the loop at RAM's start
   below the first code; :733 2 to 4 and :740 3 to 5, :731's two lowerings counted on.
3. **`TableEntry` at step 4**, not step 3: the table kept its write limits until the routines' immediates replaced
   them.
4. **The hulls boxed**: 4 KiB inline made two cores larger than the stack-array lint allows in the ISA's flag-word
   tests; only a translation reads them.
5. **The context**: the table at 224, the context 65 760 bytes (240 and 65 776 since exceptions feature 1 added the
   run's start); `BlockOut`'s write limits 0 until the engine sets them, and the routines' store leaves written with 0
   and patched at the first key check.
6. **The wipes test** is `crates/sim-model-bench/tests/benchmarks/wipes.rs`: `membench-code` on the CPU-only machine
   flushes once by `BKPT #1`, none to `BKPT #2`, 4 in all.
7. **The doc comments of `code.rs`'s tests** (the diff read, drafted for the human): the four tests whose counts the
   lowering changed name it, `each_write_into_translated_code_flushes_once_whatever_its_bytes` (the first run's
   lowering), `a_store_that_changes_code_then_faults_flushes_once` (its first translation's lowering and the loop's),
   `a_clone_and_bus_mut_flush_a_shared_translator_once` (the clone's hulls empty, `bus_mut` keeps them), and
   `a_core_of_other_code_or_a_clone_flushes_the_cache_once`, renamed
   `a_core_of_other_code_or_a_clone_flushes_the_cache_for_its_key_and_its_lowering`; no assertion changes.
8. **`./x bench` against feature 17's tip**: `generated` equal on every benchmark; each window -0.18 % to +0.00 %,
   all -0.04 %; Rust -2.11 % to +0.77 %. Wall time waits for `./x bench-reference` under its gates.

## Commits not kept
The commits this note names that neither main nor memory-access holds (478d007ea, 1efde2143 and 9c5e37f5a) were
prototypes, spikes, baselines, or states before a rebase; they weren't kept, and the numbers here stand.
